//! Fast start for the built-in node: download the published testnet chain snapshot (a rolling GitHub
//! release), check its SHA-256 and unpack it into the node's data dir, so a new node continues from a
//! recent height instead of syncing every block from genesis for hours.
//!
//! The release (tag `snapshot-testnet`) carries `SNAPSHOT.json`, `SHA256SUMS` and
//! `boing-testnet-snapshot.tar.gz`. The archive holds the data dir's contents at its root and no keys
//! or node identity. Assets are replaced daily, so a hash mismatch triggers one re-read of the manifest.

use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tauri::{AppHandle, Emitter, State};

use crate::node_runner::{has_chain_data, http_client, node_root, NodeState};

const SNAPSHOT_BASE: &str =
    "https://github.com/Boing-Network/boing.network/releases/download/snapshot-testnet";
const EXPECTED_CHAIN_ID: u64 = 6913;
/// Per-node files the snapshot leaves out. When replacing existing data they're carried over, so the
/// node keeps its peer identity and its validator vote-safety records.
const KEEP_FROM_OLD: &[&str] = &[
    "p2p_identity.key",
    "bft_safety.bin",
    "chain/last_local_vote_round.bin",
    "chain/observed_votes.bin",
    "blobs",
];

#[derive(Deserialize, Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SnapshotManifest {
    #[serde(alias = "chain_id")]
    chain_id: u64,
    height: u64,
    #[serde(alias = "created_at")]
    created_at: String,
    file: String,
    #[serde(alias = "size_bytes")]
    size_bytes: u64,
    sha256: String,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct SnapshotProgress {
    stage: &'static str,
    done: u64,
    total: Option<u64>,
}

fn emit(app: &AppHandle, stage: &'static str, done: u64, total: Option<u64>) {
    let _ = app.emit(
        "node-snapshot-progress",
        SnapshotProgress { stage, done, total },
    );
}

fn parse_manifest(json: &str) -> Result<SnapshotManifest, String> {
    let m: SnapshotManifest = serde_json::from_str(json)
        .map_err(|e| format!("The snapshot description is unreadable: {e}"))?;
    if m.chain_id != EXPECTED_CHAIN_ID {
        return Err(format!(
            "The snapshot is for chain {}, not the testnet.",
            m.chain_id
        ));
    }
    if m.file.contains('/') || m.file.contains('\\') || !m.file.ends_with(".tar.gz") {
        return Err("The snapshot description names an unexpected file.".into());
    }
    if m.sha256.len() != 64 || !m.sha256.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err("The snapshot description has no valid checksum.".into());
    }
    Ok(SnapshotManifest {
        sha256: m.sha256.to_ascii_lowercase(),
        ..m
    })
}

async fn fetch_manifest() -> Result<SnapshotManifest, String> {
    let text = http_client()?
        .get(format!("{SNAPSHOT_BASE}/SNAPSHOT.json"))
        .send()
        .await
        .and_then(|r| r.error_for_status())
        .map_err(|e| format!("Couldn't reach the snapshot: {e}"))?
        .text()
        .await
        .map_err(|e| e.to_string())?;
    parse_manifest(&text)
}

/// The latest published snapshot, or null when none is published (or it can't be reached).
#[tauri::command]
pub async fn node_snapshot_info() -> Result<Option<SnapshotManifest>, String> {
    Ok(fetch_manifest().await.ok())
}

/// Download `m.file` to `dest`, hashing as it goes. Returns the lowercase SHA-256.
async fn download(
    m: &SnapshotManifest,
    dest: &Path,
    on_progress: impl Fn(u64, Option<u64>),
) -> Result<String, String> {
    let mut resp = http_client()?
        .get(format!("{SNAPSHOT_BASE}/{}", m.file))
        .send()
        .await
        .and_then(|r| r.error_for_status())
        .map_err(|e| format!("Couldn't download the snapshot: {e}"))?;
    let total = resp.content_length().or(Some(m.size_bytes));
    let mut out = File::create(dest).map_err(|e| e.to_string())?;
    let mut hasher = Sha256::new();
    let (mut n, mut last) = (0u64, 0u64);
    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|e| format!("The download was interrupted: {e}. Try again."))?
    {
        hasher.update(&chunk);
        out.write_all(&chunk)
            .map_err(|e| format!("Couldn't save the snapshot (is the disk full?): {e}"))?;
        n += chunk.len() as u64;
        if n - last > 1024 * 1024 {
            on_progress(n, total);
            last = n;
        }
    }
    out.flush().map_err(|e| e.to_string())?;
    Ok(hex::encode(hasher.finalize()))
}

/// Reader that counts the compressed bytes consumed, for unpack progress.
struct Counting<R> {
    inner: R,
    read: Arc<AtomicU64>,
}

impl<R: Read> Read for Counting<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.inner.read(buf)?;
        self.read.fetch_add(n as u64, Ordering::Relaxed);
        Ok(n)
    }
}

/// Unpack only regular files and directories, each confined to `dest` (no links, no `..`).
fn unpack(archive_path: &Path, dest: &Path, on_progress: impl Fn(u64, u64)) -> Result<(), String> {
    let file = File::open(archive_path).map_err(|e| e.to_string())?;
    let total = file.metadata().map(|m| m.len()).unwrap_or(0);
    let read = Arc::new(AtomicU64::new(0));
    let gz = flate2::read::GzDecoder::new(Counting {
        inner: io::BufReader::new(file),
        read: read.clone(),
    });
    let mut archive = tar::Archive::new(gz);
    fs::create_dir_all(dest).map_err(|e| e.to_string())?;
    let mut count = 0u64;
    for entry in archive
        .entries()
        .map_err(|e| format!("The snapshot archive is damaged: {e}"))?
    {
        let mut entry = entry.map_err(|e| format!("The snapshot archive is damaged: {e}"))?;
        let kind = entry.header().entry_type();
        if !(kind.is_file() || kind.is_dir()) {
            continue;
        }
        entry
            .unpack_in(dest)
            .map_err(|e| format!("Couldn't unpack the snapshot (is the disk full?): {e}"))?;
        count += 1;
        if count.is_multiple_of(2000) {
            on_progress(read.load(Ordering::Relaxed), total);
        }
    }
    on_progress(total, total);
    Ok(())
}

/// Move `rel` from `old` into `new` if it exists in `old` (replacing any copy in `new`).
fn carry_over(old: &Path, new: &Path, rel: &str) -> io::Result<()> {
    let from = old.join(rel);
    if !from.exists() {
        return Ok(());
    }
    let to = new.join(rel);
    if let Some(parent) = to.parent() {
        fs::create_dir_all(parent)?;
    }
    if to.is_dir() {
        fs::remove_dir_all(&to)?;
    } else if to.exists() {
        fs::remove_file(&to)?;
    }
    fs::rename(from, to)
}

/// Swap the unpacked snapshot in as the data dir, keeping the node's own identity and safety files.
fn install_unpacked(root: &Path, unpacked: &Path) -> Result<(), String> {
    let data = root.join("data");
    let old = root.join("data.replaced");
    if old.exists() {
        let _ = fs::remove_dir_all(&old);
    }
    if data.exists() {
        fs::rename(&data, &old).map_err(|e| {
            format!("Couldn't move the old chain data aside (is another program using it?): {e}")
        })?;
        for rel in KEEP_FROM_OLD {
            carry_over(&old, unpacked, rel).map_err(|e| format!("Couldn't keep {rel}: {e}"))?;
        }
    }
    fs::rename(unpacked, &data).map_err(|e| e.to_string())?;
    if old.exists() {
        let _ = fs::remove_dir_all(&old);
    }
    Ok(())
}

fn cleanup(paths: &[&PathBuf]) {
    for p in paths {
        if p.is_dir() {
            let _ = fs::remove_dir_all(p);
        } else {
            let _ = fs::remove_file(p);
        }
    }
}

/// Download, verify and unpack the latest snapshot into the node's data dir. The node must be stopped.
/// With existing chain data, `replace` must be true; the node's identity and vote-safety files are kept.
#[tauri::command]
pub async fn node_snapshot_install(
    app: AppHandle,
    state: State<'_, NodeState>,
    replace: bool,
) -> Result<SnapshotManifest, String> {
    let root = node_root(&app)?;
    {
        let mut inner = state.inner.lock().map_err(|e| e.to_string())?;
        if let Some(child) = inner.child.as_mut() {
            if matches!(child.try_wait(), Ok(None)) {
                return Err("Stop the node before loading a snapshot.".into());
            }
        }
        if inner.restoring {
            return Err("A snapshot is already being loaded.".into());
        }
        if has_chain_data(&root.join("data")) && !replace {
            return Err("This node already has chain data.".into());
        }
        inner.restoring = true;
    }
    let archive = root.join("snapshot.tar.gz.partial");
    let unpacked = root.join("data.snapshot-partial");
    let result = async {
        let mut m = fetch_manifest().await?;
        let progress = |n, total| emit(&app, "downloading", n, total);
        let mut sha = download(&m, &archive, progress).await?;
        if sha != m.sha256 {
            // The release is refreshed daily; a download can straddle the swap. Re-read once.
            m = fetch_manifest().await?;
            if sha != m.sha256 {
                emit(&app, "downloading", 0, Some(m.size_bytes));
                sha = download(&m, &archive, progress).await?;
            }
            if sha != m.sha256 {
                return Err(format!(
                    "The snapshot's checksum doesn't match ({sha} vs {}). Nothing was changed.",
                    m.sha256
                ));
            }
        }
        emit(&app, "unpacking", 0, None);
        let (app2, archive2, unpacked2, root2) =
            (app.clone(), archive.clone(), unpacked.clone(), root.clone());
        tauri::async_runtime::spawn_blocking(move || {
            if unpacked2.exists() {
                let _ = fs::remove_dir_all(&unpacked2);
            }
            unpack(&archive2, &unpacked2, |done, total| {
                emit(&app2, "unpacking", done, Some(total))
            })?;
            install_unpacked(&root2, &unpacked2)
        })
        .await
        .map_err(|e| e.to_string())??;
        emit(&app, "done", 0, None);
        Ok::<SnapshotManifest, String>(m)
    }
    .await;
    cleanup(&[&archive, &unpacked]);
    if let Ok(mut inner) = state.inner.lock() {
        inner.restoring = false;
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    /// End to end against the published snapshot (network, ~280 MB):
    /// `BOING_SNAPSHOT_TEST_ROOT=/tmp/x cargo test -p boing-network-hub --lib live_snapshot -- --ignored`
    #[test]
    #[ignore]
    fn live_snapshot_downloads_verifies_and_unpacks() {
        let root = PathBuf::from(
            std::env::var("BOING_SNAPSHOT_TEST_ROOT").expect("set BOING_SNAPSHOT_TEST_ROOT"),
        );
        fs::create_dir_all(&root).unwrap();
        let m = tauri::async_runtime::block_on(fetch_manifest()).unwrap();
        let archive = root.join("snapshot.tar.gz.partial");
        let sha = tauri::async_runtime::block_on(download(&m, &archive, |_, _| {})).unwrap();
        assert_eq!(sha, m.sha256, "checksum");
        let unpacked = root.join("data.snapshot-partial");
        unpack(&archive, &unpacked, |_, _| {}).unwrap();
        install_unpacked(&root, &unpacked).unwrap();
        let _ = fs::remove_file(&archive);
        assert!(has_chain_data(&root.join("data")));
        eprintln!(
            "snapshot height {} unpacked into {}",
            m.height,
            root.join("data").display()
        );
    }

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("boing-snap-test-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn manifest_checks() {
        let ok = r#"{"chain_id":6913,"height":123,"block_hash":"0xab","state_root":"0xcd","created_at":"2026-12-07T10:00:00Z","node_commit":"x","file":"boing-testnet-snapshot.tar.gz","size_bytes":280000000,"sha256":"ABCDEF0123456789abcdef0123456789abcdef0123456789abcdef0123456789"}"#;
        let m = parse_manifest(ok).unwrap();
        assert_eq!(m.height, 123);
        assert!(m.sha256.chars().all(|c| !c.is_ascii_uppercase()));
        assert!(parse_manifest(&ok.replace("6913", "6914")).is_err());
        assert!(parse_manifest(&ok.replace("boing-testnet-snapshot", "../x")).is_err());
        assert!(parse_manifest(&ok.replace("ABCDEF", "XYZ")).is_err());
    }

    #[test]
    fn unpacks_files_and_skips_links() {
        let dir = tmp("unpack");
        let archive = dir.join("a.tar.gz");
        {
            let gz = flate2::write::GzEncoder::new(
                File::create(&archive).unwrap(),
                flate2::Compression::fast(),
            );
            let mut b = tar::Builder::new(gz);
            let data = b"hello";
            let mut h = tar::Header::new_gnu();
            h.set_size(data.len() as u64);
            h.set_mode(0o644);
            h.set_cksum();
            b.append_data(&mut h, "chain/blocks.bin", &data[..])
                .unwrap();
            let mut l = tar::Header::new_gnu();
            l.set_entry_type(tar::EntryType::Symlink);
            l.set_size(0);
            b.append_link(&mut l, "evil", "/etc/passwd").unwrap();
            b.into_inner().unwrap().finish().unwrap();
        }
        let out = dir.join("out");
        unpack(&archive, &out, |_, _| {}).unwrap();
        assert_eq!(fs::read(out.join("chain/blocks.bin")).unwrap(), b"hello");
        assert!(fs::symlink_metadata(out.join("evil")).is_err());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn replacing_keeps_identity_and_safety_files() {
        let root = tmp("replace");
        let data = root.join("data");
        fs::create_dir_all(data.join("chain")).unwrap();
        fs::write(data.join("p2p_identity.key"), b"id").unwrap();
        fs::write(data.join("chain/last_local_vote_round.bin"), b"vote").unwrap();
        fs::write(data.join("chain/old-block"), b"old").unwrap();
        let unpacked = root.join("data.snapshot-partial");
        fs::create_dir_all(unpacked.join("chain")).unwrap();
        fs::write(unpacked.join("chain/new-block"), b"new").unwrap();
        install_unpacked(&root, &unpacked).unwrap();
        assert_eq!(fs::read(data.join("p2p_identity.key")).unwrap(), b"id");
        assert_eq!(
            fs::read(data.join("chain/last_local_vote_round.bin")).unwrap(),
            b"vote"
        );
        assert!(data.join("chain/new-block").exists());
        assert!(!data.join("chain/old-block").exists());
        assert!(!root.join("data.replaced").exists() && !unpacked.exists());
        let _ = fs::remove_dir_all(&root);
    }
}
