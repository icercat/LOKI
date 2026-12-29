//! A local, latched privacy switch. It never changes the user's feature settings.
use serde::Serialize;
use std::{
    fs,
    path::PathBuf,
    sync::{
        LazyLock, Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
};
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_global_shortcut::{Code, GlobalShortcutExt, Shortcut, ShortcutState};
use tokio::sync::watch;

pub const MENU: &str = "privacy-switch";
pub const PAUSED: &str = "隱私暫停中，請按 Scroll Lock 或從系統匣恢復。";
static EPOCH: LazyLock<watch::Sender<u64>> = LazyLock::new(|| watch::channel(0).0);

pub fn epoch() -> u64 {
    *EPOCH.borrow()
}
pub fn paused() -> bool {
    epoch() % 2 == 1
}

pub async fn changed(start: u64) {
    let mut seen = EPOCH.subscribe();
    let _ = seen.wait_for(|value| *value != start).await;
}

#[derive(Clone, Copy, Serialize)]
pub struct Status {
    epoch: u64,
    paused: bool,
    shortcut: bool,
    saved: bool,
}

struct Switch {
    marker: PathBuf,
    pressed: AtomicBool,
    registered: AtomicBool,
    saved: Mutex<bool>,
}

fn press(held: &AtomicBool, down: bool) -> bool {
    !held.swap(down, Ordering::SeqCst) && down
}

impl Switch {
    fn status(&self) -> Status {
        let saved = self.saved.lock().unwrap_or_else(PoisonError::into_inner);
        let epoch = epoch();
        Status {
            epoch,
            paused: epoch % 2 == 1,
            shortcut: self.registered.load(Ordering::Acquire),
            saved: *saved,
        }
    }
}

// A marker only records whether privacy is latched. Do not overwrite older
// microphone or screen settings, even if the app restarts while paused.
pub fn start(app: &AppHandle, dir: PathBuf) {
    let marker = dir.join("privacy-paused");
    if marker.try_exists().unwrap_or(true) {
        EPOCH.send_replace(1);
    }
    app.manage(Switch {
        marker,
        pressed: AtomicBool::new(false),
        registered: AtomicBool::new(false),
        saved: Mutex::new(true),
    });
    let registered = app.global_shortcut().on_shortcut(
        Shortcut::new(None, Code::ScrollLock),
        |app, _, event| {
            let switch = app.state::<Switch>();
            if press(&switch.pressed, event.state() == ShortcutState::Pressed) {
                toggle(app);
            }
        },
    );
    app.state::<Switch>()
        .registered
        .store(registered.is_ok(), Ordering::Release);
    if let Err(problem) = registered {
        tracing::warn!(%problem, "Scroll Lock unavailable, use the local privacy switch");
    }
}

fn change(app: &AppHandle, requested: Option<bool>) -> Status {
    let switch = app.state::<Switch>();
    let mut saved = switch.saved.lock().unwrap_or_else(PoisonError::into_inner);
    let now = requested.unwrap_or_else(|| !paused());
    if now != paused() {
        EPOCH.send_modify(|value| *value += 1);
        if now {
            crate::quick::cancel_wake(app);
        }
        crate::watch::refresh(app);
        // Notify all microphone owners before doing any disk I/O.
        let _ = app.emit(
            "privacy-changed",
            Status {
                epoch: epoch(),
                paused: now,
                shortcut: switch.registered.load(Ordering::Acquire),
                saved: true,
            },
        );
    }
    *saved = if now {
        switch
            .marker
            .parent()
            .is_some_and(|dir| fs::create_dir_all(dir).is_ok())
            && (fs::File::create_new(&switch.marker).is_ok() || switch.marker.is_file())
    } else {
        match fs::remove_file(&switch.marker) {
            Ok(()) => true,
            Err(err) => err.kind() == std::io::ErrorKind::NotFound,
        }
    };
    drop(saved);
    let status = switch.status();
    let _ = app.emit("privacy-changed", status);
    crate::startup::sync_privacy(app, status.paused);
    status
}

pub fn toggle(app: &AppHandle) {
    change(app, None);
}

#[tauri::command]
pub fn privacy_status(app: AppHandle) -> Status {
    app.state::<Switch>().status()
}

#[tauri::command]
pub fn set_privacy(window: tauri::WebviewWindow, paused: bool) -> Result<Status, String> {
    if window.label() != "main" {
        return Err("請從本機主視窗切換隱私暫停。".into());
    }
    Ok(change(window.app_handle(), Some(paused)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn holding_scroll_lock_never_toggles_it_back() {
        let held = AtomicBool::new(false);
        let changes: Vec<_> = [true, true, true, false, false, true, false]
            .into_iter()
            .map(|down| press(&held, down))
            .collect();
        assert_eq!(changes, [true, false, false, false, false, true, false]);
    }
}
