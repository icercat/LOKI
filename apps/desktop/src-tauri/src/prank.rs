//! A temporary, click-through negative of one monitor. The snapshot stays
//! inside the local overlay and never enters the observation pipeline.

use std::time::Duration;

use base64::{Engine, engine::general_purpose::STANDARD};
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindowBuilder};
use tokio::sync::Mutex;

use crate::{avatar, shell::Shell};

const LABEL: &str = "prank";
const LIFETIME: Duration = Duration::from_secs(2);

pub fn dismiss(app: &AppHandle) {
    if let Some(window) = app.get_webview_window(LABEL) {
        let _ = window.destroy();
    }
}

#[tauri::command]
pub async fn preview_prank(app: AppHandle) -> Result<(), String> {
    show(&app).await
}

pub async fn play(app: &AppHandle) {
    if let Err(problem) = show(app).await {
        tracing::warn!(%problem, "no desktop effect");
    }
}

async fn enabled(app: &AppHandle) -> bool {
    let prefs = app.state::<Mutex<Shell>>().lock().await.avatar();
    prefs.shown && prefs.pranks
}

async fn show(app: &AppHandle) -> Result<(), String> {
    if !enabled(app).await || app.get_webview_window(LABEL).is_some() {
        return Ok(());
    }
    let spot = avatar::spot(app).ok_or("請先顯示桌面角色")?;
    let screen = app
        .monitor_from_point(f64::from(spot.0), f64::from(spot.1))
        .map_err(|err| err.to_string())?
        .ok_or("找不到角色所在的螢幕")?;
    let encoded = tauri::async_runtime::spawn_blocking(move || {
        crate::screen::negative_source(spot).map(|jpeg| STANDARD.encode(jpeg))
    })
    .await
    .map_err(|err| err.to_string())??;
    if !enabled(app).await {
        return Ok(());
    }
    let window = WebviewWindowBuilder::new(app, LABEL, WebviewUrl::App("prank.html".into()))
        .title("Loki · 惡作劇影像")
        .decorations(false)
        .visible(false)
        .focused(false)
        .focusable(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .content_protected(true)
        .initialization_script(format!(
            "document.addEventListener('DOMContentLoaded',()=>{{document.images[0].src='data:image/jpeg;base64,{encoded}' }},{{once:true}})"
        ))
        .build().map_err(|err| err.to_string())?;
    let display = || -> tauri::Result<()> {
        window.set_ignore_cursor_events(true)?;
        window.set_position(*screen.position())?;
        window.set_size(*screen.size())?;
        window.show()
    };
    let result = if enabled(app).await {
        display()
    } else {
        Ok(())
    };
    if result.is_ok() {
        tokio::time::sleep(LIFETIME).await;
    }
    let _ = window.destroy();
    result.map_err(|error| error.to_string())
}
