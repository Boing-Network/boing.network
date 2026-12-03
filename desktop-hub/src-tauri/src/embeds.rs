//! Native child webview for the Testnet site (boing.network/testnet).
//!
//! Observer, Wallet and Finance are built into the Hub UI. The Boing sites send
//! `X-Frame-Options: DENY` / `frame-ancestors 'none'`, so the one remaining embedded site gets its
//! own top-level webview, placed over the hub's content area, instead of an `<iframe>`. The
//! webview loads a remote origin and gets no IPC: capabilities only grant the bundled app origin.

use tauri::{
    webview::{NewWindowResponse, PageLoadEvent, WebviewBuilder},
    Emitter, LogicalPosition, LogicalSize, Manager, Url, WebviewUrl,
};

const LABEL_PREFIX: &str = "embed-";

/// Hosts the embedded site may navigate to or open popups on (e.g. Testnet → Express /connect).
fn is_boing_host(url: &Url) -> bool {
    let Some(host) = url.host_str() else {
        return false;
    };
    let host = host.to_ascii_lowercase();
    if matches!(url.scheme(), "http") {
        return host == "localhost" || host == "127.0.0.1";
    }
    if url.scheme() != "https" {
        return false;
    }
    [
        "boing.network",
        "boing.express",
        "boing.observer",
        "boing.finance",
    ]
    .iter()
    .any(|d| host == *d || host.ends_with(&format!(".{d}")))
}

fn is_embed_id(id: &str) -> bool {
    id == "network"
}

fn label(id: &str) -> String {
    format!("{LABEL_PREFIX}{id}")
}

#[allow(deprecated)]
fn open_in_browser<R: tauri::Runtime>(app: &tauri::AppHandle<R>, url: &Url) {
    use tauri_plugin_shell::ShellExt;
    if url.scheme() == "https" || url.scheme() == "http" {
        let _ = app.shell().open(url.as_str(), None);
    }
}

#[derive(Clone, serde::Serialize)]
struct EmbedLoaded {
    id: String,
    url: String,
}

/// Create (first time) or move + show the webview for `id` at the given logical rect,
/// relative to the main window's content area.
#[tauri::command]
pub async fn embed_show(
    app: tauri::AppHandle,
    id: String,
    url: String,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
) -> Result<(), String> {
    if !is_embed_id(&id) {
        return Err(format!("unknown embed {id}"));
    }
    let parsed = Url::parse(&url).map_err(|e| e.to_string())?;
    if !is_boing_host(&parsed) {
        return Err(format!("refusing to embed {url}"));
    }
    let pos = LogicalPosition::new(x.max(0.0), y.max(0.0));
    let size = LogicalSize::new(width.max(1.0), height.max(1.0));
    let label = label(&id);

    if let Some(wv) = app.get_webview(&label) {
        wv.set_position(pos).map_err(|e| e.to_string())?;
        wv.set_size(size).map_err(|e| e.to_string())?;
        wv.show().map_err(|e| e.to_string())?;
        return Ok(());
    }

    let window = app
        .get_window("main")
        .ok_or_else(|| "main window not found".to_string())?;
    let nav_app = app.clone();
    let popup_app = app.clone();
    let load_app = app.clone();
    let load_id = id.clone();
    let builder = WebviewBuilder::new(&label, WebviewUrl::External(parsed))
        // Links to other sites open in the system browser instead of replacing the app.
        .on_navigation(move |u| {
            if is_boing_host(u)
                || u.scheme() == "about"
                || u.scheme() == "data"
                || u.scheme() == "blob"
            {
                true
            } else {
                open_in_browser(&nav_app, u);
                false
            }
        })
        // Boing popups (wallet /connect signing) stay in-app so window.opener works;
        // anything else goes to the system browser.
        .on_new_window(move |u, _features| {
            if is_boing_host(&u) {
                NewWindowResponse::Allow
            } else {
                open_in_browser(&popup_app, &u);
                NewWindowResponse::Deny
            }
        })
        .on_page_load(move |_wv, payload| {
            if payload.event() == PageLoadEvent::Finished {
                let _ = load_app.emit_to(
                    "main",
                    "hub-embed-loaded",
                    EmbedLoaded {
                        id: load_id.clone(),
                        url: payload.url().to_string(),
                    },
                );
            }
        });

    window
        .add_child(builder, pos, size)
        .map_err(|e| e.to_string())?;
    Ok(())
}

/// Hide every embedded app (Home / QA views, modals and overlays that must sit on top).
#[tauri::command]
pub fn embed_hide_all(app: tauri::AppHandle) -> Result<(), String> {
    for (label, wv) in app.webviews() {
        if label.starts_with(LABEL_PREFIX) {
            wv.hide().map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

#[tauri::command]
pub fn embed_reload(app: tauri::AppHandle, id: String) -> Result<(), String> {
    match app.get_webview(&label(&id)) {
        Some(wv) => wv.reload().map_err(|e| e.to_string()),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_testnet_is_embedded() {
        assert!(is_embed_id("network"));
        for id in ["observer", "express", "finance", "qa", ""] {
            assert!(!is_embed_id(id), "{id}");
        }
    }

    #[test]
    fn boing_hosts() {
        let ok = [
            "https://boing.observer/",
            "https://boing.express/connect?x=1",
            "https://app.boing.finance/swap",
            "https://boing.network/testnet",
            "http://localhost:5173/",
        ];
        for u in ok {
            assert!(is_boing_host(&Url::parse(u).unwrap()), "{u}");
        }
        let bad = [
            "http://boing.observer/",
            "https://boing.observer.evil.com/",
            "https://evilboing.network/",
            "https://example.com/",
            "file:///etc/passwd",
        ];
        for u in bad {
            assert!(!is_boing_host(&Url::parse(u).unwrap()), "{u}");
        }
    }
}
