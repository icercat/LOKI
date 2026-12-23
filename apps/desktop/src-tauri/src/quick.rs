//! A small window for a quick word with Loki, opened from anywhere by a
//! shortcut.

use std::str::FromStr;

use tauri::{
    AppHandle, Emitter, LogicalSize, Manager, PhysicalPosition, PhysicalSize, State, WebviewUrl,
    WebviewWindow, WebviewWindowBuilder,
};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut, ShortcutState};
use tokio::sync::Mutex;

use crate::shell::Shell;

const LABEL: &str = "quick";
const SHOWN: &str = "quick-shown";
const WIDTH: f64 = 640.0;
const HEIGHTS: std::ops::RangeInclusive<f64> = 64.0..=560.0;
/// From the bottom of the usable screen.
const LIFT: f64 = 96.0;

fn window(app: &AppHandle) -> Option<WebviewWindow> {
    app.get_webview_window(LABEL)
}

/// Built on first use and kept, so later it opens at once.
fn build(app: &AppHandle) -> tauri::Result<WebviewWindow> {
    WebviewWindowBuilder::new(app, LABEL, WebviewUrl::App("quick.html".into()))
        .title("Loki")
        .inner_size(WIDTH, *HEIGHTS.start())
        .transparent(true)
        .decorations(false)
        .shadow(false)
        .resizable(false)
        .always_on_top(true)
        .visible_on_all_workspaces(true)
        .skip_taskbar(true)
        .visible(false)
        .build()
}

/// Stands it on its usual line, on the screen where the pointer is.
fn place(app: &AppHandle, window: &WebviewWindow) -> tauri::Result<()> {
    let pointer = app.cursor_position().ok();
    let under_pointer = pointer
        .and_then(|at| app.monitor_from_point(at.x, at.y).ok())
        .flatten();
    let Some(monitor) = under_pointer.or(app.primary_monitor()?) else {
        return window.center();
    };
    let (area, scale) = (monitor.work_area(), monitor.scale_factor());
    let height = f64::from(window.outer_size()?.height) / window.scale_factor()?;
    let size: PhysicalSize<u32> = LogicalSize::new(WIDTH, height).to_physical(scale);
    let left = area.position.x + (area.size.width as i32 - size.width as i32) / 2;
    let bottom = area.position.y + area.size.height as i32 - (LIFT * scale) as i32;
    let top = (bottom - size.height as i32).max(area.position.y);
    window.set_position(PhysicalPosition::new(left, top))
}

fn show(app: &AppHandle) -> tauri::Result<()> {
    let window = window(app).map_or_else(|| build(app), Ok)?;
    place(app, &window)?;
    window.show()?;
    window.set_focus()?;
    app.emit_to(LABEL, SHOWN, ())
}

fn toggle(app: &AppHandle) {
    let in_use = window(app).filter(|window| {
        window.is_visible().unwrap_or(false) && window.is_focused().unwrap_or(false)
    });
    let done = in_use.map_or_else(|| show(app), |window| window.hide());
    if let Err(problem) = done {
        tracing::warn!(%problem, "the quick window did not open");
    }
}

/// A hidden window would keep the app alive with nothing to click.
pub fn close(app: &AppHandle) {
    if let Some(window) = window(app)
        && let Err(problem) = window.destroy()
    {
        tracing::warn!(%problem, "the quick window stayed");
    }
}

fn parse(shortcut: &str) -> Result<Shortcut, String> {
    Shortcut::from_str(shortcut).map_err(|_| "無法使用這組按鍵".to_owned())
}

/// Listens for the shortcut. An empty one means none.
pub fn listen(app: &AppHandle, shortcut: &str) -> Result<(), String> {
    if shortcut.is_empty() {
        return Ok(());
    }
    app.global_shortcut()
        .on_shortcut(parse(shortcut)?, |app, _, event| {
            if event.state() == ShortcutState::Pressed {
                toggle(app);
            }
        })
        .map_err(|error| {
            tracing::warn!(%error, shortcut, "the shortcut is not available");
            "這組按鍵已被其他程式使用".to_owned()
        })
}

#[tauri::command]
pub async fn set_shortcut(
    app: AppHandle,
    shell: State<'_, Mutex<Shell>>,
    shortcut: String,
) -> Result<String, String> {
    let mut shell = shell.lock().await;
    let before = shell.shortcut().to_owned();
    if !shortcut.is_empty() {
        parse(&shortcut)?;
    }
    let keys = app.global_shortcut();
    keys.unregister_all().map_err(|error| error.to_string())?;
    let done = listen(&app, &shortcut).and_then(|()| shell.save_shortcut(&shortcut));
    if let Err(problem) = done {
        let _ = keys.unregister_all();
        if let Err(lost) = listen(&app, &before) {
            tracing::warn!(%lost, "the earlier shortcut did not come back");
        }
        return Err(problem);
    }
    if shortcut.is_empty() {
        close(&app);
    }
    Ok(shortcut)
}

#[tauri::command]
pub fn hide_quick(app: AppHandle) -> Result<(), String> {
    window(&app)
        .map_or(Ok(()), |window| window.hide())
        .map_err(|error| error.to_string())
}

/// Grows upwards: the bottom edge, where the text is typed, stays put.
#[tauri::command]
pub fn size_quick(app: AppHandle, height: f64) -> Result<(), String> {
    let resize = |window: WebviewWindow| -> tauri::Result<()> {
        let scale = window.scale_factor()?;
        let height = if height.is_finite() { height } else { 0.0 };
        let height = height.clamp(*HEIGHTS.start(), *HEIGHTS.end());
        let size: PhysicalSize<u32> = LogicalSize::new(WIDTH, height).to_physical(scale);
        let (at, before) = (window.outer_position()?, window.outer_size()?);
        let mut top = at.y + before.height as i32 - size.height as i32;
        if let Some(monitor) = window.current_monitor()? {
            top = top.max(monitor.work_area().position.y);
        }
        window.set_size(size)?;
        window.set_position(PhysicalPosition::new(at.x, top))
    };
    window(&app)
        .map_or(Ok(()), resize)
        .map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::prefs::DEFAULT_SHORTCUT;

    #[test]
    fn shortcuts_are_checked_before_use() {
        assert!(parse(DEFAULT_SHORTCUT).is_ok());
        assert!(parse("Alt+KeyL").is_ok());
        assert!(parse("Nonsense+Q").is_err());
    }
}
