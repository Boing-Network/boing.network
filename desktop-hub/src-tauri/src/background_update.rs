//! Periodic Hub update check for a Hub left running (usually in the tray).
//!
//! Each Hub build is pinned to one node release (`node_runner::NODE_RELEASE`), and the Hub only
//! checks for its own updates at startup or from Settings. Validators keep the Hub open for days, so
//! without this their node stays on an old release until it starts rejecting blocks.
//!
//! Every few hours, when nobody is using the Hub and the node isn't installing or restoring a
//! snapshot, this checks the updater feed. If an update exists it stops the node (keeping the
//! "start with the Hub" setting), installs the update and relaunches; the relaunched Hub downloads
//! the new node release and starts it again (`node_runner::autostart`).

use std::time::{Duration, Instant};

use tauri::{AppHandle, Manager};
use tauri_plugin_updater::UpdaterExt;

use crate::node_runner::{self, NodeState};

/// How often a running Hub looks for an update. The startup check covers the first interval.
const CHECK_EVERY: Duration = Duration::from_secs(4 * 60 * 60);
/// How soon to try again when a check was due but not safe.
const RETRY_AFTER: Duration = Duration::from_secs(10 * 60);

#[derive(Debug, PartialEq, Eq)]
enum Next {
    Check,
    Wait(Duration),
}

/// What to do now, given the time since the last check and whether an update would interrupt
/// someone (window in use) or something (node install or snapshot restore).
fn next_step(since_last: Duration, window_in_use: bool, node_busy: bool) -> Next {
    if since_last < CHECK_EVERY {
        Next::Wait(CHECK_EVERY - since_last)
    } else if window_in_use || node_busy {
        Next::Wait(RETRY_AFTER)
    } else {
        Next::Check
    }
}

/// The main window is on screen and focused, so someone may be in the middle of something.
fn window_in_use(app: &AppHandle) -> bool {
    app.get_webview_window("main").is_some_and(|w| {
        w.is_visible().unwrap_or(false)
            && w.is_focused().unwrap_or(false)
            && !w.is_minimized().unwrap_or(false)
    })
}

pub fn start(app: &AppHandle) {
    let app = app.clone();
    std::thread::Builder::new()
        .name("hub-background-update".into())
        .spawn(move || {
            let mut last = Instant::now();
            loop {
                let node_busy = app.state::<NodeState>().busy();
                match next_step(last.elapsed(), window_in_use(&app), node_busy) {
                    Next::Wait(d) => std::thread::sleep(d),
                    Next::Check => {
                        last = Instant::now();
                        if let Err(e) = tauri::async_runtime::block_on(check_and_install(&app)) {
                            tracing::warn!("background update check failed: {e}");
                        }
                    }
                }
            }
        })
        .map(|_| ())
        .unwrap_or_else(|e| tracing::warn!("background update thread failed to start: {e}"));
}

async fn check_and_install(app: &AppHandle) -> Result<(), String> {
    let updater = app.updater().map_err(|e| e.to_string())?;
    let Some(update) = updater.check().await.map_err(|e| e.to_string())? else {
        return Ok(());
    };
    tracing::info!("background update: installing Hub {}", update.version);
    let bytes = update
        .download(|_, _| {}, || {})
        .await
        .map_err(|e| e.to_string())?;
    // Re-check just before installing: the download can take minutes.
    if window_in_use(app) || app.state::<NodeState>().busy() {
        return Err("deferred: Hub in use after download".into());
    }
    // Stop the node first (autostart stays on, so the new Hub starts it again). On Windows the
    // installer exits the process without the normal exit hook that would otherwise do this.
    node_runner::shutdown(app);
    if let Err(e) = update.install(bytes) {
        // The Hub keeps running on the old version: bring the node back (autostart is still on)
        // instead of leaving a validator offline until someone starts it by hand.
        node_runner::autostart(app);
        return Err(format!("install failed, node restarted: {e}"));
    }
    // Windows: the installer has exited the process and restarts the Hub itself.
    app.restart();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn waits_for_the_interval_then_for_a_safe_moment() {
        let h = Duration::from_secs(3600);
        assert_eq!(next_step(h, false, false), Next::Wait(CHECK_EVERY - h));
        assert_eq!(next_step(CHECK_EVERY, false, false), Next::Check);
        assert_eq!(next_step(CHECK_EVERY, true, false), Next::Wait(RETRY_AFTER));
        assert_eq!(next_step(CHECK_EVERY, false, true), Next::Wait(RETRY_AFTER));
        assert_eq!(next_step(CHECK_EVERY * 3, false, false), Next::Check);
    }
}
