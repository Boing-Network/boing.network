use tauri::{
    menu::{Menu, MenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    Manager, RunEvent, WindowEvent,
};
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;

mod background_update;
mod node_runner;
mod node_snapshot;
mod operator_token;
#[cfg(target_os = "windows")]
mod single_instance_windows;
mod wallet;

#[tauri::command]
async fn close_splash_and_show_main(app: tauri::AppHandle) -> Result<(), String> {
    let splash = app.get_webview_window("splashscreen").ok_or_else(|| {
        let msg = "splash window not found";
        boing_telemetry::component_warn(
            "boing_network_hub::commands",
            "hub",
            "splash_not_found",
            msg,
        );
        msg.to_string()
    })?;
    let main_win = app.get_webview_window("main").ok_or_else(|| {
        let msg = "main window not found";
        boing_telemetry::component_warn(
            "boing_network_hub::commands",
            "hub",
            "main_window_not_found",
            msg,
        );
        msg.to_string()
    })?;
    splash.close().map_err(|e| {
        let s = e.to_string();
        boing_telemetry::component_warn(
            "boing_network_hub::commands",
            "hub",
            "splash_close_failed",
            &s,
        );
        s
    })?;
    main_win.show().map_err(|e| {
        let s = e.to_string();
        boing_telemetry::component_warn(
            "boing_network_hub::commands",
            "hub",
            "main_show_failed",
            &s,
        );
        s
    })?;
    main_win.set_focus().map_err(|e| {
        let s = e.to_string();
        boing_telemetry::component_warn(
            "boing_network_hub::commands",
            "hub",
            "main_focus_failed",
            &s,
        );
        s
    })?;
    Ok(())
}

fn show_main_window(app: &tauri::AppHandle) {
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.show();
        let _ = win.set_focus();
    }
}

/// Second instance was launched; surface the existing Hub (splash or main, e.g. from tray).
#[cfg(not(any(target_os = "android", target_os = "ios")))]
fn focus_running_hub_instance(app: &tauri::AppHandle) {
    if let Some(splash) = app.get_webview_window("splashscreen") {
        let _ = splash.show();
        let _ = splash.set_focus();
        return;
    }
    show_main_window(app);
}

const TRAY_MENU_SHOW: &str = "tray_show";
const TRAY_MENU_QUIT: &str = "tray_quit";

fn setup_tray(app: &tauri::AppHandle) -> tauri::Result<()> {
    let show_item = MenuItem::with_id(
        app,
        TRAY_MENU_SHOW,
        "Show Boing Network Hub",
        true,
        None::<&str>,
    )?;
    let quit_item = MenuItem::with_id(app, TRAY_MENU_QUIT, "Quit", true, None::<&str>)?;
    let tray_menu = Menu::with_items(app, &[&show_item, &quit_item])?;

    let mut tray = TrayIconBuilder::with_id("hub_tray")
        .menu(&tray_menu)
        // Left-click restores the window; use the menu (e.g. right-click on Windows) for Quit.
        .show_menu_on_left_click(false)
        .tooltip(
            "Boing Network Hub — closing the window keeps the hub in the tray. Click to reopen, or use Quit to exit.",
        );

    if let Some(icon) = app.default_window_icon() {
        tray = tray.icon(icon.clone());
    }

    let tray_click_app = app.clone();

    tray.on_menu_event(move |app, event| {
        if event.id() == TRAY_MENU_SHOW {
            show_main_window(app);
        } else if event.id() == TRAY_MENU_QUIT {
            app.exit(0);
        }
    })
    .on_tray_icon_event(move |_tray, event| match event {
        TrayIconEvent::Click {
            button,
            button_state,
            ..
        } if button == MouseButton::Left && button_state == MouseButtonState::Up => {
            show_main_window(&tray_click_app);
        }
        TrayIconEvent::DoubleClick { .. } => {
            show_main_window(&tray_click_app);
        }
        _ => {}
    })
    .build(app)?;

    Ok(())
}

/// Hide the main window to the system tray instead of exiting when the user closes it.
/// Registered on [`tauri::Builder::on_window_event`] so it always runs with the window pipeline
/// (attaching only in `.setup()` on the webview can miss the hook on some platforms).
fn main_window_close_to_tray(window: &tauri::Window, event: &WindowEvent) {
    if window.label() != "main" {
        return;
    }
    let WindowEvent::CloseRequested { api, .. } = event else {
        return;
    };
    api.prevent_close();
    let _ = window.hide();
}

fn init_hub_tracing() {
    let _ = tracing_subscriber::registry()
        .with(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .with(tracing_subscriber::fmt::layer())
        .try_init();
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    init_hub_tracing();

    let mut builder = tauri::Builder::default();

    #[cfg(target_os = "windows")]
    {
        builder = builder.plugin(single_instance_windows::init(|app, _args, _cwd| {
            focus_running_hub_instance(app);
        }));
    }

    #[cfg(all(
        not(target_os = "android"),
        not(target_os = "ios"),
        not(target_os = "windows")
    ))]
    {
        builder = builder.plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            focus_running_hub_instance(app);
        }));
    }

    builder
        .manage(wallet::WalletState::default())
        .manage(node_runner::NodeState::default())
        .plugin(tauri_plugin_shell::init())
        .plugin(tauri_plugin_process::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .on_window_event(main_window_close_to_tray)
        .invoke_handler(tauri::generate_handler![
            close_splash_and_show_main,
            operator_token::get_operator_token,
            operator_token::set_operator_token,
            operator_token::clear_operator_token,
            wallet::wallet_status,
            wallet::wallet_generate_phrase,
            wallet::wallet_create,
            wallet::wallet_import_key,
            wallet::wallet_unlock,
            wallet::wallet_lock,
            wallet::wallet_add_account,
            wallet::wallet_rename_account,
            wallet::wallet_sign,
            wallet::wallet_sign_message,
            wallet::wallet_reveal,
            wallet::wallet_change_password,
            wallet::wallet_remove,
            wallet::wallet_forget,
            node_runner::node_info,
            node_runner::node_install,
            node_runner::node_start,
            node_runner::node_stop,
            node_runner::node_stop_stray,
            node_runner::node_set_ports,
            node_runner::node_health,
            node_runner::node_log_tail,
            node_runner::node_key_ensure,
            node_runner::node_key_reveal,
            node_runner::node_set_keep_awake,
            node_runner::node_open_data_dir,
            node_snapshot::node_snapshot_info,
            node_snapshot::node_snapshot_install,
        ])
        .setup(|app| {
            // On Windows, ensure app data dir exists so WebView2 can create EBWebView (see tauri-apps/tauri#12787)
            #[cfg(target_os = "windows")]
            if let Ok(data_dir) = app.path().app_data_dir() {
                let _ = std::fs::create_dir_all(&data_dir);
            }

            let handle = app.handle().clone();
            setup_tray(&handle).inspect_err(|e| {
                boing_telemetry::component_error(
                    "boing_network_hub",
                    "hub",
                    "setup_tray_failed",
                    e.to_string(),
                );
            })?;

            // Resume the built-in node if it was running when the Hub last closed.
            node_runner::autostart(&handle);

            // A Hub left open for days would otherwise keep an old node release.
            background_update::start(&handle);

            Ok(())
        })
        .build(tauri::generate_context!())
        .unwrap_or_else(|e| {
            boing_telemetry::component_error(
                "boing_network_hub",
                "hub",
                "tauri_run_failed",
                e.to_string(),
            );
            panic!("error while running Boing Network Hub: {e}");
        })
        .run(|app, event| {
            if let RunEvent::Exit = event {
                node_runner::shutdown(app);
            }
        });
}
