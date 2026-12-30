//! Login is explicit. Launching a normal shortcut always opens the main window.
use std::ffi::OsString;

const LOGIN: &str = "--login";
const ONLY: &str = "--avatar-only";

pub fn avatar_only(args: impl IntoIterator<Item = OsString>) -> bool {
    let mut args = args.into_iter();
    args.next().as_deref() == Some(LOGIN.as_ref())
        && args.next().as_deref() == Some(ONLY.as_ref())
        && args.next().is_none()
}

#[cfg(windows)]
mod windows {
    use std::{os::windows::process::CommandExt, process::Command};

    const KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
    const NAME: &str = "Loki Qwen";

    fn reg() -> Command {
        let system = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
        let mut cmd = Command::new(std::path::PathBuf::from(system).join("System32/reg.exe"));
        cmd.creation_flags(0x0800_0000);
        cmd
    }

    fn entry(mode: &str) -> Result<String, String> {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let path = exe.to_str().ok_or("無法讀取程式路徑")?;
        let extra = if mode == "avatar" {
            " --avatar-only"
        } else {
            ""
        };
        Ok(format!(r#""{path}" --login{extra}"#))
    }

    pub fn mode() -> Result<String, String> {
        let output = reg()
            .args(["query", KEY, "/v", NAME])
            .output()
            .map_err(|e| e.to_string())?;
        if output.status.success() {
            let value = String::from_utf8_lossy(&output.stdout);
            for expected in ["avatar", "main"] {
                let own = entry(expected)?;
                if value.trim_end().ends_with(&own) {
                    return Ok(expected.into());
                }
            }
            return Err(format!("已有其他名為 {NAME} 的登入項目"));
        }
        Ok("off".into())
    }

    pub fn set(next: &str) -> Result<String, String> {
        let previous = mode()?;
        let result = match next {
            "off" if previous == "off" => return Ok(previous),
            "off" => reg().args(["delete", KEY, "/v", NAME, "/f"]).output(),
            "avatar" | "main" => {
                let value = entry(next)?;
                if value.encode_utf16().count() > 260 {
                    return Err("程式路徑太長，無法加入登入項目".into());
                }
                reg()
                    .args(["add", KEY, "/v", NAME, "/t", "REG_SZ", "/d", &value, "/f"])
                    .output()
            }
            _ => return Err("不支援的啟動方式".into()),
        }
        .map_err(|e| e.to_string())?;
        if !result.status.success() {
            return Err("Windows 無法變更登入項目".into());
        }
        mode()
    }
}

#[tauri::command]
pub fn startup_mode() -> Result<String, String> {
    #[cfg(windows)]
    return windows::mode();
    #[cfg(not(windows))]
    Ok("unsupported".into())
}

#[tauri::command]
pub fn set_startup(window: tauri::WebviewWindow, mode: String) -> Result<String, String> {
    if window.label() != "main" {
        return Err("請從主視窗設定".into());
    }
    #[cfg(windows)]
    return windows::set(&mode);
    #[cfg(not(windows))]
    Err(format!("這個系統尚未支援登入啟動：{mode}"))
}

#[cfg(test)]
mod tests {
    #[test]
    fn only_an_explicit_login_can_hide_the_main_window() {
        for (args, expected) in [
            (vec![], false),
            (vec!["--login"], false),
            (vec!["--avatar-only"], false),
            (vec!["--login", "--avatar-only"], true),
        ] {
            assert_eq!(
                super::avatar_only(args.into_iter().map(std::ffi::OsString::from)),
                expected
            );
        }
    }
}

struct TrayScreenChoice(tauri::menu::CheckMenuItem<tauri::Wry>);
struct TrayPrivacy(tauri::menu::CheckMenuItem<tauri::Wry>);

pub fn sync_privacy(app: &tauri::AppHandle, paused: bool) {
    use tauri::Manager;
    if let Some(item) = app.try_state::<TrayPrivacy>() {
        let _ = item.inner().0.set_checked(paused);
    }
    if let Some(tray) = app.tray_by_id("loki-tray") {
        let _ = tray.set_tooltip(Some(if paused {
            "Loki Qwen · 隱私暫停中"
        } else {
            "Loki Qwen"
        }));
    }
}

pub fn sync_screen_choice(app: &tauri::AppHandle, checked: bool) {
    use tauri::Manager;
    if let Some(choice) = app.try_state::<TrayScreenChoice>()
        && let Err(error) = choice.inner().0.set_checked(checked)
    {
        tracing::warn!(%error, "could not update the screen choice in the tray");
    }
}

pub fn tray(app: &tauri::AppHandle, single_screen: bool) -> tauri::Result<()> {
    use tauri::{
        Manager,
        menu::{Menu, MenuItem},
        tray::TrayIconBuilder,
    };
    let item = |id: &str, title: &str| MenuItem::with_id(app, id, title, true, None::<&str>);
    let screen_choice = crate::avatar::screen_choice(app, single_screen)?;
    let privacy = tauri::menu::CheckMenuItem::with_id(
        app,
        crate::privacy::MENU,
        "隱私暫停",
        true,
        crate::privacy::paused(),
        None::<&str>,
    )?;
    let menu = Menu::with_items(
        app,
        &[
            &item(crate::avatar::OPEN, "開啟 Loki Qwen")?,
            &item("tray-quick", "快速對話")?,
            &privacy,
            &item("tray-obs", "舊版 OBS 字幕視窗（開啟／關閉）")?,
            &item("tray-avatar", "顯示／隱藏桌面角色")?,
            &screen_choice,
            &item("tray-pass", "角色滑鼠穿透")?,
            &item("tray-interact", "恢復角色互動")?,
            &item(crate::avatar::QUIT, "結束 Loki Qwen")?,
        ],
    )?;
    if let Some(icon) = app.default_window_icon() {
        TrayIconBuilder::with_id("loki-tray")
            .icon(icon.clone())
            .tooltip("Loki Qwen")
            .menu(&menu)
            .show_menu_on_left_click(true)
            .build(app)?;
        app.manage(TrayScreenChoice(screen_choice));
        app.manage(TrayPrivacy(privacy));
        sync_privacy(app, crate::privacy::paused());
    }
    Ok(())
}

#[tauri::command]
pub fn avatar_passthrough(app: tauri::AppHandle, enabled: bool) -> Result<(), String> {
    if enabled && app.tray_by_id("loki-tray").is_none() {
        return Err("無法使用系統匣，請保持角色可互動".into());
    }
    crate::avatar::window(&app)
        .ok_or("請先顯示桌面角色")?
        .set_ignore_cursor_events(enabled)
        .map_err(|e| e.to_string())
}
