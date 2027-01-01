//! Opt-in, local OBS source. The script only sees a sprite sheet, numeric
//! frame descriptors and fixed animation cues. No sockets, captions or chat data.
use crate::{
    Shell,
    theme::{Action, Avatar, BUILT_IN, Themes},
};
use image::{ImageFormat, ImageReader};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{
    fs,
    io::{Cursor, Write},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use tauri::{AppHandle, Emitter, Manager, WebviewWindow};
use tokio::sync::Mutex;
use uuid::Uuid;

const SCRIPT: &str = "loki.lua";
const STATE: &str = "avatar.json";
const SHEET: &str = "sheet.png";
const PRANK_DURATION: Duration = Duration::from_secs(4);
const PRANK_INTERVAL: Duration = Duration::from_secs(10);

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Effect {
    Trio,
    Teleport,
    Flip,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(
    tag = "action",
    content = "effect",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum PrankRequest {
    Status,
    Enable,
    Disable,
    Play(Effect),
    Stop,
}

#[derive(Serialize)]
pub struct PrankStatus {
    enabled: bool,
    active: Option<Effect>,
    remaining_ms: u64,
    ready_in_ms: u64,
}

#[derive(Clone, Copy)]
struct Playing {
    effect: Effect,
    started: i64,
    until: Instant,
}

pub struct Bridge {
    folder: PathBuf,
    live: Option<Live>,
    // Local to this session. Stopping or toggling cannot skip the interval.
    pranks_enabled: bool,
    playing: Option<Playing>,
    ready_at: Option<Instant>,
}

struct Live {
    avatar: Avatar,
    revision: Uuid,
    pose: Action,
    updated: i64,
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
    fn set_pose(&mut self, pose: &str) {
        let actions = &self.avatar.actions;
        self.pose = actions.get(pose).copied().unwrap_or(actions["idle"]);
        self.updated = time::OffsetDateTime::now_utc().unix_timestamp();
    }

    fn snapshot(&self, playing: Option<Playing>) -> serde_json::Value {
        let idle = self.avatar.actions["idle"];
        let mut state = json!({
            "revision": self.revision,
            "frame": self.avatar.frame,
            "idle": idle,
            "walk": self.avatar.actions.get("walk"),
            "pose": self.pose,
            "busy": self.pose != idle,
            "updated": self.updated,
        });
        // Neither a pose heartbeat nor a new atlas can renew a prank, and
        // playing/stopping one must not renew a stale speaking pose.
        if let Some(play) = playing {
            let actions = &self.avatar.actions;
            let pose = actions
                .get("mischievous")
                .or_else(|| actions.get("happy"))
                .unwrap_or(&idle);
            state["prank"] = json!({
                "kind": play.effect,
                "started": play.started,
                "pose": pose,
            });
        }
        state
    }

    fn publish(&self, folder: &Path, playing: Option<Playing>) -> Result<(), String> {
        replace(folder, STATE, self.snapshot(playing).to_string().as_bytes())
            .map_err(|e| format!("無法更新 OBS 角色狀態：{e}"))
    }
}

impl Bridge {
    pub fn new(data: &Path) -> Self {
        Self {
            folder: data.join("obs"),
            live: None,
            pranks_enabled: false,
            playing: None,
            ready_at: None,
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
            pose: avatar.actions["idle"],
            updated: time::OffsetDateTime::now_utc().unix_timestamp(),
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
        next.publish(&self.folder, self.active(Instant::now()))?;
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
            self.pranks_enabled = false;
            self.playing = None;
        }
        Ok(())
    }

    fn active(&self, now: Instant) -> Option<Playing> {
        self.playing.filter(|play| now < play.until)
    }

    fn pose(&mut self, pose: &str, now: Instant) -> Result<(), String> {
        let playing = self.active(now);
        if let Some(live) = &mut self.live {
            live.set_pose(pose);
            live.publish(&self.folder, playing)?;
        }
        Ok(())
    }

    fn prank(&mut self, request: PrankRequest, now: Instant) -> Result<PrankStatus, String> {
        let live = self.live.as_ref().ok_or("請先開啟 OBS 角色來源")?;
        match request {
            PrankRequest::Status => {}
            PrankRequest::Enable => self.pranks_enabled = true,
            PrankRequest::Disable | PrankRequest::Stop => {
                if self.playing.is_some() {
                    live.publish(&self.folder, None)?;
                    self.playing = None;
                }
                if matches!(request, PrankRequest::Disable) {
                    self.pranks_enabled = false;
                }
            }
            PrankRequest::Play(effect) => {
                if !self.pranks_enabled {
                    return Err("請先開啟觀眾惡作劇".into());
                }
                if self.ready_at.is_some_and(|ready| now < ready) {
                    return Err("惡作劇冷卻中，請稍後再試".into());
                }
                let play = Playing {
                    effect,
                    started: time::OffsetDateTime::now_utc().unix_timestamp(),
                    until: now + PRANK_DURATION,
                };
                live.publish(&self.folder, Some(play))?;
                self.playing = Some(play);
                self.ready_at = Some(now + PRANK_INTERVAL);
            }
        }
        let active = self.active(now);
        let remaining = |until: Instant| until.saturating_duration_since(now).as_millis() as u64;
        Ok(PrankStatus {
            enabled: self.pranks_enabled,
            active: active.map(|play| play.effect),
            remaining_ms: active.map_or(0, |play| remaining(play.until)),
            ready_in_ms: self.ready_at.map_or(0, remaining),
        })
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
pub async fn obs_prank(
    window: WebviewWindow,
    request: PrankRequest,
) -> Result<PrankStatus, String> {
    if window.label() != "main" {
        return Err("請從主視窗設定".into());
    }
    let app = window.app_handle();
    let bridge = app.state::<Mutex<Bridge>>();
    let mut bridge = bridge.lock().await;
    let now = Instant::now();
    let status = bridge.prank(request, now)?;
    if matches!(request, PrankRequest::Play(_)) {
        let handle = app.clone();
        let until = now + PRANK_DURATION;
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep_until(until.into()).await;
            let bridge = handle.state::<Mutex<Bridge>>();
            let mut bridge = bridge.lock().await;
            // A delayed cleanup must never cancel a newer cue.
            if bridge.playing.is_some_and(|play| play.until == until)
                && let Err(error) = bridge.prank(PrankRequest::Stop, Instant::now())
            {
                tracing::warn!(%error, "OBS could not clear its expired animation");
            }
        });
    }
    Ok(status)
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
    bridge.lock().await.pose(&pose, Instant::now())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn exported(bridge: &Bridge) -> serde_json::Value {
        serde_json::from_slice(&fs::read(bridge.folder.join(STATE)).unwrap()).unwrap()
    }

    #[test]
    fn daily_companions_publish_their_own_walk_and_tool_sheets() {
        let temp = tempfile::tempdir().unwrap();
        let data = temp.path();
        let mut bridge = Bridge::new(data);
        for id in ["frostey-rabbit", "loki-night-owl", "loki-frostfire"] {
            bridge.enable(data, id).unwrap();
            let (avatar, bytes) = Themes::new(data).avatar(id).unwrap();
            assert!(fs::read(bridge.folder.join(SHEET)).unwrap() == bytes);
            bridge.pose("tool", Instant::now()).unwrap();
            let state = exported(&bridge);
            assert_eq!(state["walk"], json!(avatar.actions["walk"]));
            assert_eq!(state["pose"], json!(avatar.actions["tool"]));
        }
    }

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
        let talking = live.avatar.actions["talking"];
        bridge.pose("talking", Instant::now()).unwrap();
        let speaking = exported(&bridge);
        assert_eq!(speaking["pose"], json!(talking));
        assert_eq!(speaking["busy"], true);
        bridge.pose("PRIVATE-CHAT", Instant::now()).unwrap();
        let unknown = exported(&bridge);
        assert_eq!(unknown["pose"], unknown["idle"]);
        assert!(!unknown.to_string().contains("PRIVATE-CHAT"));
        assert!(unknown.get("text").is_none());
        assert_eq!(Bridge::new(data).path(), Some(script.clone()));
        fs::write(&script, "-- previous export").unwrap();
        bridge.enable(data, "loki-classic").unwrap();
        assert_eq!(
            fs::read(&script).unwrap(),
            include_bytes!("../../../../tools/obs/loki.lua").as_slice()
        );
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
    fn manual_only_and_cooldown_survives_stop_and_toggles() {
        use PrankRequest::*;
        let dir = tempfile::tempdir().unwrap();
        let mut bridge = Bridge::new(dir.path());
        let now = Instant::now();
        assert!(bridge.prank(Enable, now).is_err());
        bridge.enable(dir.path(), BUILT_IN).unwrap();
        assert!(!bridge.prank(Status, now).unwrap().enabled);
        assert!(bridge.prank(Play(Effect::Trio), now).is_err());
        bridge.prank(Enable, now).unwrap();
        assert!(exported(&bridge).get("prank").is_none());

        let playing = bridge.prank(Play(Effect::Trio), now).unwrap();
        assert_eq!(playing.active, Some(Effect::Trio));
        assert_eq!((playing.remaining_ms, playing.ready_in_ms), (4000, 10000));
        assert!(bridge.prank(Play(Effect::Flip), now).is_err());
        let stopped = bridge.prank(Stop, now).unwrap();
        assert!(stopped.enabled && stopped.active.is_none());
        assert!(exported(&bridge).get("prank").is_none());
        bridge.prank(Disable, now).unwrap();
        bridge.prank(Enable, now).unwrap();
        assert!(
            bridge
                .prank(Play(Effect::Flip), now + PRANK_DURATION)
                .is_err()
        );
        let later = now + PRANK_INTERVAL;
        bridge.prank(Play(Effect::Flip), later).unwrap();
        bridge.prank(Disable, later).unwrap();
        assert!(exported(&bridge).get("prank").is_none());
        bridge.prank(Enable, later).unwrap();
        bridge.disable().unwrap();
        bridge.enable(dir.path(), BUILT_IN).unwrap();
        assert!(!bridge.prank(Status, later).unwrap().enabled);
        assert!(bridge.prank(Enable, later).unwrap().ready_in_ms > 0);
    }

    #[test]
    fn only_fixed_cues_cross_the_bridge_and_pose_updates_do_not_extend_them() {
        use PrankRequest::*;
        for bad in [
            json!({"action": "play", "effect": "PRIVATE-CHAT"}),
            json!({"action": "play", "effect": "trio", "text": "PRIVATE-CHAT"}),
            json!({"action": "play", "effect": "flip", "duration": 100}),
        ] {
            assert!(serde_json::from_value::<PrankRequest>(bad).is_err());
        }
        let dir = tempfile::tempdir().unwrap();
        let mut bridge = Bridge::new(dir.path());
        bridge.enable(dir.path(), BUILT_IN).unwrap();
        let now = Instant::now();
        bridge.prank(Enable, now).unwrap();
        bridge.pose("talking", now).unwrap();
        bridge.live.as_mut().unwrap().updated = 12;
        let play = serde_json::from_value(json!({"action": "play", "effect": "teleport"})).unwrap();
        bridge.prank(play, now).unwrap();
        let first = exported(&bridge);
        assert_eq!(first["updated"], 12);
        assert_eq!(first["prank"]["kind"], "teleport");
        assert_eq!(first["prank"].as_object().unwrap().len(), 3);
        bridge
            .pose("PRIVATE-CHAT", now + Duration::from_secs(2))
            .unwrap();
        let next = exported(&bridge);
        assert!(!next.to_string().contains("PRIVATE-CHAT"));
        assert_eq!(first["prank"], next["prank"]);
        assert_eq!(next["pose"], next["idle"]);
        let end = now + PRANK_DURATION;
        assert!(bridge.prank(Status, end).unwrap().active.is_none());
        bridge.pose("talking", end).unwrap();
        assert!(exported(&bridge).get("prank").is_none());
        assert_eq!(exported(&bridge)["pose"], first["pose"]);
    }

    #[test]
    fn prank_expression_falls_back_to_happy_then_idle() {
        let dir = tempfile::tempdir().unwrap();
        let mut bridge = Bridge::new(dir.path());
        bridge.enable(dir.path(), BUILT_IN).unwrap();
        let live = bridge.live.as_mut().unwrap();
        let playing = Some(Playing {
            effect: Effect::Flip,
            started: 1,
            until: Instant::now() + PRANK_DURATION,
        });
        let idle = live.avatar.actions["idle"];
        let happy = Action { row: 1, ..idle };
        let grin = Action { row: 2, ..idle };
        live.avatar.actions.insert("happy".into(), happy);
        live.avatar.actions.insert("mischievous".into(), grin);
        assert_eq!(live.snapshot(playing)["prank"]["pose"], json!(grin));
        live.avatar.actions.remove("mischievous");
        assert_eq!(live.snapshot(playing)["prank"]["pose"], json!(happy));
        live.avatar.actions.remove("happy");
        assert_eq!(live.snapshot(playing)["prank"]["pose"], json!(idle));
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
