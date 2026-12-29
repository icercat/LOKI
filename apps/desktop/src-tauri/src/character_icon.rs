use std::sync::{
    Mutex as Lock,
    atomic::{AtomicU64, Ordering},
};

use tauri::{AppHandle, Manager, image::Image};
use tokio::sync::Mutex;

use crate::{
    shell::Shell,
    theme::{BUILT_IN, Themes},
};

#[derive(Default)]
pub struct Icons {
    revision: AtomicU64,
    current: Lock<Option<Image<'static>>>,
}

impl Icons {
    pub fn current(&self) -> Option<Image<'static>> {
        self.current
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }
}

fn tray_side(app: &AppHandle) -> u32 {
    if cfg!(windows) {
        let scale = app
            .primary_monitor()
            .ok()
            .flatten()
            .map_or(1.0, |monitor| monitor.scale_factor());
        (16.0 * scale).round().clamp(16.0, 64.0) as u32
    } else {
        64
    }
}

/// Image decoding is expensive. An old request must never undo a newer choice.
pub fn refresh(app: &AppHandle) {
    let revision = app.state::<Icons>().revision.fetch_add(1, Ordering::SeqCst) + 1;
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        let (data, id) = {
            let state = handle.state::<Mutex<Shell>>();
            let shell = state.lock().await;
            let id = shell.theme().map_or_else(|_| BUILT_IN.to_owned(), |t| t.id);
            (shell.data_dir.clone(), id)
        };
        let side = tray_side(&handle);
        let Ok(Some((picture, small))) = tauri::async_runtime::spawn_blocking(move || {
            let themes = Themes::new(&data);
            themes
                .window_and_tray(&id, side)
                .or_else(|| themes.window_and_tray(BUILT_IN, side))
        })
        .await
        else {
            return;
        };
        let icon = Image::new_owned(picture.into_raw(), 256, 256);
        let tray_icon = Image::new_owned(small.into_raw(), side, side);
        let apply = handle.clone();
        let _ = handle.run_on_main_thread(move || {
            let state = apply.state::<Icons>();
            if state.revision.load(Ordering::SeqCst) != revision {
                return;
            }
            *state
                .current
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(icon.clone());
            for (label, window) in apply.webview_windows() {
                if let Err(error) = window.set_icon(icon.clone()) {
                    tracing::warn!(%error, %label, "the window kept its previous icon");
                }
            }
            if let Some(tray) = apply.tray_by_id("loki-tray")
                && let Err(error) = tray.set_icon(Some(tray_icon))
            {
                tracing::warn!(%error, "the tray kept its previous icon");
            }
        });
    });
}
