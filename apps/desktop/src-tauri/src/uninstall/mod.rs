//! Interactive Windows uninstall review. This runs before the normal windows,
//! account access, microphone startup and the embedded host.
//! Only this isolated process registers these three IPC commands.
mod paths;
mod plan;

use paths::Guard;
use plan::{Entry, Kind, Manifest, text};
use rfd::{MessageButtons, MessageDialog, MessageDialogResult, MessageLevel};
use serde::Serialize;
use std::sync::Mutex;
use tauri::{
    AppHandle, Manager, State, WebviewUrl, WebviewWindow, WebviewWindowBuilder, WindowEvent,
};

// Matched by nsis/uninstall.nsh. Even a normal exit (0) cannot imply success.
const REMOVED_PROFILE: i32 = 42;
const PROCEED: i32 = 43;
const CANCEL: i32 = 44;

struct Review {
    guard: Guard,
    manifest: Manifest,
    bundle: String,
    // None until a removal attempt. Held across native dialogs and cleanup.
    result: Mutex<Option<i32>>,
}

#[derive(Default, Serialize)]
struct Outcome {
    cancelled: bool,
    errors: Vec<String>,
    // Invalid selections are correctable and have made no changes.
    validation: Option<String>,
}

impl Outcome {
    fn invalid(reason: String) -> Self {
        Self {
            validation: Some(reason),
            ..Self::default()
        }
    }
}

#[tauri::command]
fn uninstall_manifest(review: State<'_, Review>) -> Manifest {
    review.manifest.clone()
}

fn confirm(window: &WebviewWindow, zh: bool, prompt: &str, paths: &str) -> bool {
    MessageDialog::new()
        .set_parent(window)
        .set_level(MessageLevel::Warning)
        .set_buttons(MessageButtons::OkCancel)
        .set_title(text(zh, "解除安裝 Loki Omni", "Uninstall Loki Omni"))
        .set_description(format!("{prompt}\n\n{paths}"))
        .show()
        == MessageDialogResult::Ok
}

fn confirm_all(window: &WebviewWindow, zh: bool, selected: &[&Entry]) -> bool {
    let own = selected
        .iter()
        .filter(|e| !e.kind.external())
        .map(|e| e.path.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    if !own.is_empty()
        && !confirm(
            window,
            zh,
            text(
                zh,
                "永久刪除下列 Loki Omni 資料？本機 Server 可能與桌面版共用這些資料。此操作無法復原。",
                "Permanently delete the following Loki Omni data? The local Server may share it. This cannot be undone.",
            ),
            &own,
        )
    {
        return false;
    }
    // One native confirmation per external directory. Obtain ALL decisions
    // before touching any files, including the profile containing the grants.
    selected.iter().filter(|e| e.kind.external()).all(|e| {
        confirm(window, zh, text(zh,
            "永久刪除整個資料夾及所有子資料夾和私人檔案？不會移到資源回收筒。按「取消」可保留本次所有項目。",
            "Permanently delete this entire folder, including subfolders and personal files? This bypasses the Recycle Bin. Cancel keeps every item in this review."), &e.path)
    })
}

#[tauri::command]
async fn uninstall_apply(
    window: WebviewWindow,
    ids: Vec<usize>,
    confirmation: String,
) -> Result<Outcome, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let review = window.state::<Review>();
        let zh = review.manifest.zh;
        let busy = text(
            zh,
            "已開始清理，請勿重複操作。",
            "Cleanup has already started.",
        );
        let mut result = review.result.try_lock().map_err(|_| busy.to_string())?;
        if result.is_some() {
            return Err(busy.to_string());
        }
        let selected = match review.manifest.select(&ids, &confirmation) {
            Ok(selection) => selection,
            Err(reason) => return Ok(Outcome::invalid(reason)),
        };
        if !confirm_all(&window, zh, &selected) {
            return Ok(Outcome {
                cancelled: true,
                ..Outcome::default()
            });
        }
        if Manifest::discover(&review.guard, zh, &review.bundle) != review.manifest {
            return Ok(Outcome::invalid(
                text(
                    zh,
                    "資料夾或授權清單已變更。未執行刪除，請重新開啟解除安裝程式。",
                    "The folders or grants changed. Nothing was deleted. Restart the uninstaller.",
                )
                .into(),
            ));
        }
        let prepared = match plan::prepare(&review.guard, &selected, zh) {
            Ok(prepared) => prepared,
            Err(reason) => return Ok(Outcome::invalid(reason)),
        };
        *result = Some(PROCEED);
        let mut errors = Vec::new();
        if let Err(error) = prepared.remove(&review.guard) {
            errors.push(error);
        } else if selected.iter().any(|e| e.kind == Kind::Local) {
            *result = Some(REMOVED_PROFILE);
        }
        Ok(Outcome {
            errors,
            ..Outcome::default()
        })
    })
    .await
    .map_err(|err| err.to_string())?
}

#[tauri::command]
fn uninstall_finish(
    app: AppHandle,
    review: State<'_, Review>,
    proceed: bool,
) -> Result<(), String> {
    let result = review
        .result
        .try_lock()
        .map_err(|_| text(review.manifest.zh, "清理中", "Cleanup in progress"))?;
    app.exit(if proceed {
        result.unwrap_or(PROCEED)
    } else {
        CANCEL
    });
    Ok(())
}

fn wizard(zh: bool, drives: String) -> Result<i32, Box<dyn std::error::Error>> {
    let mut context = crate::desktop_context();
    context.config_mut().app.windows.clear();
    let bundle = context.config().identifier.clone();
    if bundle != crate::prefs::KEYCHAIN_SERVICE {
        return Ok(CANCEL);
    }
    // An ephemeral WebView profile leaves the real one unlocked for cleanup.
    let scratch = tempfile::Builder::new().prefix("loki-review-").tempdir()?;
    let guard = Guard::new(drives, scratch.path())?;
    let manifest = Manifest::discover(&guard, zh, &bundle);
    let profile = scratch.path().to_owned();
    let app = tauri::Builder::default()
        // Own the same instance lock as the desktop to prevent a second
        // launch from opening the profile during review. No arguments run.
        .plugin(tauri_plugin_single_instance::init(|app, _, _| {
            if let Some(window) = app.get_webview_window("uninstall") {
                let _ = window.set_focus();
            }
        }))
        .manage(Review {
            guard,
            manifest,
            bundle,
            result: Mutex::new(None),
        })
        .invoke_handler(tauri::generate_handler![
            uninstall_manifest,
            uninstall_apply,
            uninstall_finish
        ])
        .setup(move |app| {
            WebviewWindowBuilder::new(app, "uninstall", WebviewUrl::App("uninstall.html".into()))
                .title(text(zh, "解除安裝 Loki Omni", "Uninstall Loki Omni"))
                .inner_size(660.0, 620.0)
                .min_inner_size(520.0, 420.0)
                .center()
                .devtools(false)
                .incognito(true)
                .data_directory(profile)
                .on_navigation(|url| {
                    url.host_str() == Some("tauri.localhost")
                        && url.path() == "/uninstall.html"
                        && matches!(url.scheme(), "http" | "https")
                        && url.port().is_none()
                })
                .build()?;
            Ok(())
        })
        .on_window_event(|window, event| {
            // Closing the window is only a cancellation before removal.
            // Once started, use the explicit result and the finish buttons.
            if let WindowEvent::CloseRequested { api, .. } = event
                && !matches!(window.state::<Review>().result.try_lock(), Ok(state) if state.is_none())
            {
                api.prevent_close();
            }
        })
        .build(context)?;
    let code = app.run_return(|_, _| {});
    Ok(match code {
        REMOVED_PROFILE | PROCEED => code,
        _ => CANCEL,
    })
}

pub fn run() -> Option<i32> {
    let mut args = std::env::args_os().skip(1);
    if args.next()? != "--review-uninstall" {
        return None;
    }
    // Never give a development server or an arbitrary CLI path access.
    let lang = args.next().unwrap_or_default();
    let drives = args
        .next()
        .unwrap_or_default()
        .into_string()
        .unwrap_or_default();
    if tauri::is_dev()
        || args.next().is_some()
        || drives.is_empty()
        || !drives.bytes().all(|b| b.is_ascii_uppercase())
    {
        return Some(1);
    }
    Some(wizard(lang == "1028", drives).unwrap_or(1))
}
