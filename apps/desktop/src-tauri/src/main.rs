//! The desktop shell: a window, a host running in the same process, and the
//! few things a web page cannot do for itself.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod commands;
mod model;
mod prefs;
mod shell;

use std::path::PathBuf;

use shell::Shell;
use tauri::{Manager, RunEvent};
use tokio::sync::Mutex;

/// Points the app at another folder, for trying things without your own data.
const DATA_DIR_ENV: &str = "LOKI_DATA_DIR";

fn main() {
    tracing_subscriber::fmt().init();

    let app = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _, _| {
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.unminimize();
                let _ = window.set_focus();
            }
        }))
        .plugin(tauri_plugin_opener::init())
        .setup(|app| {
            let data_dir = std::env::var_os(DATA_DIR_ENV)
                .map(PathBuf::from)
                .or_else(loki_server::default_data_dir)
                .ok_or("this system has no folder for app data")?;
            app.manage(Mutex::new(Shell::new(data_dir)));
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::session,
            commands::use_remote_host,
            commands::use_embedded_host,
            commands::settings,
            commands::apply_model,
            commands::set_sharing,
            commands::list_models,
            commands::open_data_folder,
        ])
        .build(tauri::generate_context!());

    match app {
        Ok(app) => app.run(|app, event| {
            if let RunEvent::Exit = event {
                // Saves the partial reply before the process goes away.
                tauri::async_runtime::block_on(async {
                    app.state::<Mutex<Shell>>().lock().await.stop_host().await;
                });
            }
        }),
        Err(error) => {
            tracing::error!(%error, "the app could not start");
            std::process::exit(1);
        }
    }
}
