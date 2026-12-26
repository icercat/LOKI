//! Opt-in, local OBS source. The script only sees a sprite sheet and numeric
//! frame descriptors. No sockets, captions, file names from themes or chat data.
use crate::{
    Shell,
    theme::{Action, Avatar, BUILT_IN, Themes},
};
use image::{ImageFormat, ImageReader};
use serde_json::json;
use std::{
    fs,
    io::{Cursor, Write},
    path::{Path, PathBuf},
};
use tauri::{AppHandle, Emitter, Manager, WebviewWindow};
use tokio::sync::Mutex;
use uuid::Uuid;

const SCRIPT: &str = "loki.lua";
const STATE: &str = "avatar.json";
const SHEET: &str = "sheet.png";

pub struct Bridge {
    folder: PathBuf,
    live: Option<Live>,
}

struct Live {
    avatar: Avatar,
    revision: Uuid,
}

fn replace(folder: &Path, name: &str, bytes: &[u8]) -> std::io::Result<()> {
    let mut draft = tempfile::NamedTempFile::new_in(folder)?;
    draft.write_all(bytes)?;
    draft.persist(folder.join(name))?;
    Ok(())
}

fn sheet(avatar: &Avatar, bytes: Vec<u8>) -> Result<Vec<u8>, String> {
    let bad = "OBS 無法讀取角色圖";
    let format = image::guess_format(&bytes).map_err(|_| bad)?;
    if !matches!(format, ImageFormat::Png | ImageFormat::WebP) {
        return Err(bad.into());
    }
    let reader = ImageReader::with_format(Cursor::new(&bytes), format);
    let (w, h) = reader.into_dimensions().map_err(|_| bad)?;
    let frame = avatar.frame;
    if w > 8192
        || h > 8192
        || avatar
            .actions
            .values()
            .any(|a| a.frames * frame.width > w || (a.row + 1) * frame.height > h)
    {
        return Err("角色圖尺寸不符合動作設定".into());
    }
    if format == ImageFormat::Png {
        return Ok(bytes);
    }
    let mut buffer = Cursor::new(Vec::new());
    image::load_from_memory_with_format(&bytes, format)
        .and_then(|img| img.write_to(&mut buffer, ImageFormat::Png))
        .map_err(|_| bad)?;
    Ok(buffer.into_inner())
}

impl Live {
    fn snapshot(&self, pose: &str) -> serde_json::Value {
        let idle = self.avatar.actions["idle"];
        let action: Action = self.avatar.actions.get(pose).copied().unwrap_or(idle);
        json!({
            "revision": self.revision,
            "frame": self.avatar.frame,
            "idle": idle,
            "walk": self.avatar.actions.get("walk"),
            "pose": action,
            "busy": action != idle,
            "updated": time::OffsetDateTime::now_utc().unix_timestamp(),
        })
    }

    fn publish(&self, folder: &Path, pose: &str) -> Result<(), String> {
        replace(folder, STATE, self.snapshot(pose).to_string().as_bytes())
            .map_err(|e| format!("無法更新 OBS 角色狀態：{e}"))
    }
}

impl Bridge {
    pub fn new(data: &Path) -> Self {
        Self {
            folder: data.join("obs"),
            live: None,
        }
    }

    fn path(&self) -> Option<String> {
        self.folder
            .join(STATE)
            .is_file()
            .then(|| self.folder.join(SCRIPT).display().to_string())
    }

    fn enable(&mut self, data: &Path, theme: &str) -> Result<(), String> {
        let themes = Themes::new(data);
        let (avatar, bytes) = themes.avatar(theme).or_else(|_| themes.avatar(BUILT_IN))?;
        let bytes = sheet(&avatar, bytes)?;
        let next = Live {
            avatar,
            revision: Uuid::new_v4(),
        };
        fs::create_dir_all(&self.folder)
            .and_then(|_| {
                replace(
                    &self.folder,
                    SCRIPT,
                    include_bytes!("../../../../tools/obs/loki.lua"),
                )
            })
            .and_then(|_| replace(&self.folder, SHEET, &bytes))
            .map_err(|e| format!("無法準備 OBS 外掛：{e}"))?;
        // Publish the new layout only once the complete PNG can be read.
        next.publish(&self.folder, "idle")?;
        self.live = Some(next);
        Ok(())
    }

    fn disable(&mut self) -> Result<(), String> {
        // Keep the script registered in saved OBS collections. Without a
        // snapshot every instance draws nothing and the app no longer writes.
        for name in [STATE, SHEET] {
            if let Err(e) = fs::remove_file(self.folder.join(name))
                && e.kind() != std::io::ErrorKind::NotFound
            {
                return Err(format!("無法關閉 OBS 角色：{e}"));
            }
            self.live = None;
        }
        Ok(())
    }
}

async fn configure(app: &AppHandle, change: Option<bool>) -> Result<Option<String>, String> {
    let bridge = app.state::<Mutex<Bridge>>();
    let mut bridge = bridge.lock().await;
    if change == Some(false) {
        bridge.disable()?;
    } else if change == Some(true) || bridge.path().is_some() {
        let (dir, id) = {
            let shell = app.state::<Mutex<Shell>>();
            let shell = shell.lock().await;
            (shell.data_dir.clone(), shell.theme()?.id)
        };
        bridge.enable(&dir, &id)?;
    }
    let path = bridge.path();
    drop(bridge);
    let _ = app.emit("obs-changed", &path);
    Ok(path)
}

pub fn refresh(app: &AppHandle) {
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        if let Err(error) = configure(&handle, None).await {
            tracing::warn!(%error, "OBS could not refresh its local sprite");
        }
    });
}

#[tauri::command]
pub async fn obs_status(app: AppHandle) -> Option<String> {
    app.state::<Mutex<Bridge>>().lock().await.path()
}

#[tauri::command]
pub async fn obs_set(window: WebviewWindow, enabled: bool) -> Result<Option<String>, String> {
    if window.label() != "main" {
        return Err("請從主視窗設定".into());
    }
    configure(window.app_handle(), Some(enabled)).await
}

#[tauri::command]
pub async fn obs_pose(window: WebviewWindow, pose: String) -> Result<(), String> {
    let app = window.app_handle();
    let owner = if crate::avatar::window(app).is_some() {
        "avatar"
    } else {
        "main"
    };
    if window.label() != owner {
        return Ok(());
    }
    let bridge = app.state::<Mutex<Bridge>>();
    let bridge = bridge.lock().await;
    if let Some(live) = &bridge.live {
        live.publish(&bridge.folder, &pose)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_publishes_the_selected_sheet_and_numeric_poses() {
        let temp = tempfile::tempdir().unwrap();
        let data = temp.path();
        let mut bridge = Bridge::new(data);
        assert_eq!(bridge.path(), None);
        assert!(!bridge.folder.exists());
        bridge.enable(data, BUILT_IN).unwrap();
        let script = bridge.path().unwrap();
        assert!(
            fs::read_to_string(&script)
                .unwrap()
                .contains("obs.obs_register_source")
        );
        let live = bridge.live.as_ref().unwrap();
        let old = live.revision;
        let speaking = live.snapshot("talking");
        assert_eq!(speaking["pose"]["row"], 2);
        assert_eq!(speaking["busy"], true);
        let unknown = live.snapshot("PRIVATE-CHAT");
        assert_eq!(unknown["pose"], unknown["idle"]);
        assert!(!unknown.to_string().contains("PRIVATE-CHAT"));
        assert!(unknown.get("text").is_none());
        assert_eq!(Bridge::new(data).path(), Some(script.clone()));
        bridge.enable(data, "loki-classic").unwrap();
        assert_ne!(bridge.live.as_ref().unwrap().revision, old);
        assert_eq!(
            fs::read(bridge.folder.join(SHEET)).unwrap(),
            Themes::new(data).avatar("loki-classic").unwrap().1
        );
        bridge.disable().unwrap();
        bridge.disable().unwrap();
        assert!(bridge.path().is_none());
        assert!(bridge.live.is_none());
        assert!(Path::new(&script).exists());
        assert!(!bridge.folder.join(SHEET).exists());
    }

    #[test]
    fn a_broken_sheet_cannot_be_published_as_an_animation() {
        let dir = tempfile::tempdir().unwrap();
        let (mut avatar, png) = Themes::new(dir.path()).avatar(BUILT_IN).unwrap();
        assert!(sheet(&avatar, b"no image".to_vec()).is_err());
        avatar.actions.get_mut("idle").unwrap().row = 50;
        assert!(sheet(&avatar, png).is_err());
    }
}
