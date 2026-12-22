//! One node process per data directory.
//!
//! Two nodes writing the same data directory interleave their saves: the account state file ends
//! up ahead of (or behind) the saved chain, and after the next restart the node rejects every new
//! block with "Invalid receipts root" / "Invalid state root" until the directory is wiped. The
//! lock makes the second process refuse to start instead.
//!
//! The lock is an OS advisory lock on `<data_dir>/LOCK`, held for the life of the process and
//! released by the OS when the process exits (cleanly or not), so a stale file never blocks a
//! restart.

use std::fs::{File, OpenOptions, TryLockError};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

/// Lock file name inside the data directory.
pub const LOCK_FILE: &str = "LOCK";

/// Held for as long as this process owns the data directory. Dropping it releases the lock.
#[derive(Debug)]
pub struct DataDirLock {
    // Drop the diagnostic handle before releasing the authoritative lock.
    #[cfg(windows)]
    _pid_file: Option<File>,
    _file: File,
    path: PathBuf,
}

impl DataDirLock {
    pub fn path(&self) -> &Path {
        &self.path
    }
}

#[derive(Debug, thiserror::Error)]
pub enum DataDirLockError {
    #[error(
        "data directory {dir} is already in use by another boing-node process{holder}. \
         Running two nodes on one data directory corrupts it. Stop the other node first \
         (check services, screen/tmux sessions and containers), or give this node its own \
         --data-dir."
    )]
    InUse { dir: String, holder: String },
    #[error("cannot prepare data directory {dir}: {source}")]
    Io {
        dir: String,
        #[source]
        source: std::io::Error,
    },
}

/// Take the data-directory lock.
///
/// - `Ok(Some(lock))`: this process owns the directory; keep the value alive until exit.
/// - `Ok(None)`: the filesystem does not support file locks (some network and container bind
///   mounts); a warning is logged and the node runs unprotected rather than refusing to start.
/// - `Err(InUse)`: another process holds the lock.
pub fn acquire(data_dir: impl AsRef<Path>) -> Result<Option<DataDirLock>, DataDirLockError> {
    let dir = data_dir.as_ref();
    let io_err = |source| DataDirLockError::Io {
        dir: dir.display().to_string(),
        source,
    };
    std::fs::create_dir_all(dir).map_err(io_err)?;
    let path = dir.join(LOCK_FILE);
    let mut file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&path)
        .map_err(io_err)?;
    match file.try_lock() {
        Ok(()) => {
            // Best effort: record who holds the lock so the second process can say so.
            let _ = file.set_len(0);
            let _ = file.seek(SeekFrom::Start(0));
            let _ = writeln!(file, "{}", std::process::id());
            let _ = file.flush();
            // Windows also blocks reads through another handle to a locked file.
            // Publish the PID separately, for diagnostics only. CREATE_NEW avoids
            // overwriting existing files and the OS cleans up even on process exit.
            #[cfg(windows)]
            let pid_file = {
                use std::os::windows::fs::OpenOptionsExt;
                const FILE_FLAG_DELETE_ON_CLOSE: u32 = 0x0400_0000;
                OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .custom_flags(FILE_FLAG_DELETE_ON_CLOSE)
                    .open(dir.join("LOCK.pid"))
                    .and_then(|mut f| {
                        writeln!(f, "{}", std::process::id())?;
                        Ok(f)
                    })
                    .ok()
            };
            Ok(Some(DataDirLock {
                #[cfg(windows)]
                _pid_file: pid_file,
                _file: file,
                path,
            }))
        }
        Err(TryLockError::WouldBlock) => {
            let mut pid = String::new();
            #[cfg(windows)]
            let source = File::open(dir.join("LOCK.pid"));
            #[cfg(not(windows))]
            let source = Ok::<_, std::io::Error>(file);
            if let Ok(source) = source {
                let _ = source.take(13).read_to_string(&mut pid);
            }
            let pid = pid.trim();
            let holder =
                if !pid.is_empty() && pid.len() <= 10 && pid.bytes().all(|b| b.is_ascii_digit()) {
                    format!(" (pid {pid})")
                } else {
                    String::new()
                };
            Err(DataDirLockError::InUse {
                dir: dir.display().to_string(),
                holder,
            })
        }
        Err(TryLockError::Error(e)) => {
            tracing::warn!(
                "data directory lock unavailable on this filesystem ({e}); continuing without it. \
                 Make sure only one node uses {}",
                dir.display()
            );
            Ok(None)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fresh_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "boing-lock-{tag}-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn second_holder_is_refused_and_told_who_holds_it() {
        let dir = fresh_dir("second");
        let first = acquire(&dir).unwrap().expect("temp dir supports locks");
        assert_eq!(first.path(), dir.join(LOCK_FILE));
        let err = acquire(&dir).unwrap_err();
        let msg = err.to_string();
        assert!(matches!(err, DataDirLockError::InUse { .. }), "{msg}");
        assert!(msg.contains("already in use"), "{msg}");
        assert!(
            msg.contains(&format!("pid {}", std::process::id())),
            "{msg}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn lock_is_released_on_drop_and_a_leftover_file_does_not_block() {
        let dir = fresh_dir("drop");
        let first = acquire(&dir).unwrap().expect("temp dir supports locks");
        drop(first);
        #[cfg(windows)]
        assert!(!dir.join("LOCK.pid").exists());
        // The LOCK file is still on disk (as after a crash); only a live holder blocks.
        assert!(dir.join(LOCK_FILE).exists());
        let again = acquire(&dir).unwrap();
        assert!(again.is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(windows)]
    #[test]
    fn unavailable_pid_file_never_weakens_lock() {
        let dir = fresh_dir("pid");
        std::fs::create_dir_all(dir.join("LOCK.pid")).unwrap();
        let first = acquire(&dir).unwrap().unwrap();
        assert!(matches!(acquire(&dir), Err(DataDirLockError::InUse { .. })));
        drop(first);
        assert!(acquire(&dir).unwrap().is_some());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn different_directories_do_not_conflict() {
        let a = fresh_dir("a");
        let b = fresh_dir("b");
        let la = acquire(&a).unwrap();
        let lb = acquire(&b).unwrap();
        assert!(la.is_some() && lb.is_some());
        let _ = std::fs::remove_dir_all(&a);
        let _ = std::fs::remove_dir_all(&b);
    }
}
