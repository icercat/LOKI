//! A small window for a quick word with Loki, opened from anywhere by a
//! shortcut.

use std::{
    str::FromStr,
    sync::{
        Mutex as SyncMutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
    time::{Duration, Instant},
};

use tauri::{
    AppHandle, Emitter, LogicalSize, Manager, PhysicalPosition, PhysicalSize, State, WebviewUrl,
    WebviewWindow, WebviewWindowBuilder, WindowEvent,
};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Modifiers, Shortcut, ShortcutState};
use tokio::sync::Mutex;

use crate::{place, shell::Shell};

pub(crate) const LABEL: &str = "quick";
/// Tells its page to start or stop listening.
const TALK: &str = "quick-talk";
/// Shorter than this is a press, longer means to talk.
const HOLD: Duration = Duration::from_millis(350);
const SHOWN: &str = "quick-shown";
const HIDDEN: &str = "quick-hidden";
const WAKE_LIFETIME: Duration = Duration::from_secs(4);
const ACK_LIMIT: Duration = Duration::from_secs(12);
const LISTEN_READY: &str = "quick-listen-ready";
const LISTEN_PREF: &str = "wake-listen.enabled";
const WIDTH: f64 = 640.0;
const HEIGHTS: std::ops::RangeInclusive<f64> = 64.0..=560.0;
/// From the bottom of the usable screen.
const LIFT: f64 = 96.0;

#[derive(Default)]
pub struct Quick {
    has_focus: AtomicBool,
    /// Why the chosen shortcut does nothing.
    problem: SyncMutex<Option<String>>,
    changing: Mutex<()>,
    hold: SyncMutex<Hold>,
    /// A cold page can miss the events. Never store audio or a transcript here.
    pending: SyncMutex<Option<Wake>>,
}

struct Wake {
    index: u8,
    id: uuid::Uuid,
    shown: Instant,
    ready: Option<Instant>,
}

impl Quick {
    fn hold(&self) -> MutexGuard<'_, Hold> {
        self.hold.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn set_wake(&self, wake: Option<u8>) -> Option<uuid::Uuid> {
        let mut pending = self.pending.lock().unwrap_or_else(PoisonError::into_inner);
        *pending = wake.filter(|&index| index < 8).map(|index| Wake {
            index,
            id: uuid::Uuid::new_v4(),
            shown: Instant::now(),
            ready: None,
        });
        pending.as_ref().map(|wake| wake.id)
    }

    // Mounting and SHOWN can overlap. Neither read consumes the other's reply.
    fn wake(&self) -> Option<u8> {
        let pending = self.pending.lock().unwrap_or_else(PoisonError::into_inner);
        let wake = pending.as_ref()?;
        (wake.shown.elapsed() < WAKE_LIFETIME).then_some(wake.index)
    }

    fn acknowledge(&self, id: uuid::Uuid) -> bool {
        let mut pending = self.pending.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(wake) = pending.as_mut() else {
            return false;
        };
        if wake.id != id || wake.ready.is_some() || wake.shown.elapsed() >= ACK_LIMIT {
            return false;
        }
        wake.ready = Some(Instant::now());
        true
    }

    fn claim_listen(&self) -> bool {
        let mut pending = self.pending.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(ready) = pending.as_ref().and_then(|wake| wake.ready) {
            *pending = None;
            return ready.elapsed() < WAKE_LIFETIME;
        }
        false
    }

    fn note(&self, problem: Option<String>) {
        *self.problem.lock().unwrap_or_else(PoisonError::into_inner) = problem;
    }

    pub fn problem(&self) -> Option<String> {
        let problem = self.problem.lock().unwrap_or_else(PoisonError::into_inner);
        problem.clone()
    }
}

fn window(app: &AppHandle) -> Option<WebviewWindow> {
    app.get_webview_window(LABEL)
}

/// Built hidden ahead of time: the first press then shows a finished page, and
/// Windows cannot build one while it is handling the key.
fn prepare(app: &AppHandle) -> tauri::Result<()> {
    if window(app).is_some() {
        return Ok(());
    }
    let window = WebviewWindowBuilder::new(app, LABEL, WebviewUrl::App("quick.html".into()))
        .title("Loki")
        .inner_size(WIDTH, *HEIGHTS.start())
        .transparent(true)
        .decorations(false)
        .shadow(false)
        .resizable(false)
        .always_on_top(true)
        .visible_on_all_workspaces(true)
        .skip_taskbar(true)
        .focused(false)
        .visible(false)
        .build()?;
    if let Some(icon) = app.state::<crate::character_icon::Icons>().current() {
        let _ = window.set_icon(icon);
    }
    let kept = window.clone();
    window.on_window_event(move |event| match event {
        // Asking the window itself misses focus that sits in its page.
        WindowEvent::Focused(focused) => kept.state::<Quick>().has_focus.store(*focused, Relaxed),
        WindowEvent::CloseRequested { api, .. } => {
            api.prevent_close();
            let _ = hide(kept.app_handle());
        }
        _ => {}
    });
    Ok(())
}

/// Its page is told, so that it does not go on listening unseen.
fn hide(app: &AppHandle) -> tauri::Result<()> {
    app.state::<Quick>().set_wake(None);
    let Some(window) = window(app) else {
        return Ok(());
    };
    app.emit_to(LABEL, HIDDEN, ())?;
    window.hide()
}

/// Stands it on its usual line, on the screen where the pointer is.
fn place(app: &AppHandle, window: &WebviewWindow) -> tauri::Result<()> {
    let Some(monitor) = place::monitor_in_use(app) else {
        return window.center();
    };
    let (area, scale) = (monitor.work_area(), monitor.scale_factor());
    let height = f64::from(window.outer_size()?.height) / window.scale_factor()?;
    let size: PhysicalSize<u32> = LogicalSize::new(WIDTH, height).to_physical(scale);
    let left = area.position.x + (area.size.width as i32 - size.width as i32) / 2;
    let bottom = area.position.y + area.size.height as i32 - (LIFT * scale) as i32;
    let top = (bottom - size.height as i32).max(area.position.y);
    place::put(window, PhysicalPosition::new(left, top), size, scale)
}

/// What the shortcut's keys are doing. A press opens the window. Held down, it
/// listens until the keys are let go. A short press on an open window closes it.
#[derive(Debug, Default)]
struct Hold {
    press: u32,
    is_down: bool,
    is_talking: bool,
    was_open: bool,
}

#[derive(Debug, PartialEq, Eq)]
enum LetGo {
    StopTalking,
    Close,
    Nothing,
}

impl Hold {
    /// Names this press, to ask later whether it still lasts.
    fn press(&mut self, was_open: bool) -> u32 {
        *self = Self {
            press: self.press.wrapping_add(1),
            is_down: true,
            is_talking: false,
            was_open,
        };
        self.press
    }

    fn starts_talking(&mut self, press: u32) -> bool {
        self.is_talking = self.is_down && self.press == press;
        self.is_talking
    }

    fn let_go(&mut self) -> LetGo {
        let was_down = std::mem::take(&mut self.is_down);
        if std::mem::take(&mut self.is_talking) {
            LetGo::StopTalking
        } else if was_down && self.was_open {
            LetGo::Close
        } else {
            LetGo::Nothing
        }
    }
}

pub(crate) fn cancel_wake(app: &AppHandle) {
    let quick = app.state::<Quick>();
    quick.set_wake(None);
    quick.hold().let_go();
    let _ = app.emit_to(LABEL, "quick-listen-disabled", ());
}

fn on_press(app: &AppHandle) -> tauri::Result<()> {
    let Some(window) = window(app) else {
        return Ok(());
    };
    let quick = app.state::<Quick>();
    // A manual press supersedes even a greeting still being synthesized.
    quick.set_wake(None);
    let was_open = quick.has_focus.load(Relaxed) && window.is_visible()?;
    let press = quick.hold().press(was_open);
    if !was_open {
        show(app, &window, None)?;
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(HOLD).await;
        let quick = app.state::<Quick>();
        // Kept until the page is told: letting go must not overtake this.
        let mut hold = quick.hold();
        if !crate::privacy::paused() && hold.starts_talking(press) {
            let _ = app.emit_to(LABEL, TALK, true);
        }
    });
    Ok(())
}

fn on_release(app: &AppHandle) -> tauri::Result<()> {
    let let_go = app.state::<Quick>().hold().let_go();
    match let_go {
        LetGo::StopTalking => app.emit_to(LABEL, TALK, false),
        LetGo::Close => hide(app),
        LetGo::Nothing => Ok(()),
    }
}

fn show(
    app: &AppHandle,
    window: &WebviewWindow,
    wake: Option<u8>,
) -> tauri::Result<Option<uuid::Uuid>> {
    place(app, window)?;
    window.show()?;
    window.set_focus()?;
    let id = app.state::<Quick>().set_wake(wake);
    app.emit_to(LABEL, SHOWN, ())?;
    Ok(id)
}

/// A hidden window would keep the app alive with nothing to click.
pub fn close(app: &AppHandle) {
    app.state::<Quick>().set_wake(None);
    if let Some(window) = window(app)
        && let Err(problem) = window.destroy()
    {
        tracing::warn!(%problem, "the quick window stayed");
    }
}

/// A key alone would be taken away from every other program.
fn parse(shortcut: &str) -> Result<Shortcut, String> {
    let keys = Shortcut::from_str(shortcut).map_err(|_| "無法使用這組按鍵".to_owned())?;
    let holds = Modifiers::CONTROL | Modifiers::ALT | Modifiers::SUPER;
    if keys.mods.intersects(holds) {
        Ok(keys)
    } else {
        Err("按鍵要包含 Ctrl、Alt 或 ⌘".to_owned())
    }
}

fn listen(app: &AppHandle, shortcut: &str) -> Result<(), String> {
    if shortcut.is_empty() {
        return Ok(());
    }
    let keys = parse(shortcut)?;
    prepare(app).map_err(|error| format!("無法開啟快速對話：{error}"))?;
    app.global_shortcut()
        .on_shortcut(keys, |app, _, event| {
            let done = match event.state() {
                ShortcutState::Pressed => on_press(app),
                ShortcutState::Released => on_release(app),
            };
            if let Err(problem) = done {
                tracing::warn!(%problem, "the quick window did not open");
            }
        })
        .map_err(|error| {
            tracing::warn!(%error, shortcut, "the shortcut is not available");
            "這組按鍵已被其他程式使用".to_owned()
        })
}

/// At launch. A shortcut that is taken is reported in the settings.
pub fn start(app: &AppHandle, shortcut: &str) {
    let problem = listen(app, shortcut).err();
    app.state::<Quick>().note(problem);
}

/// The shell is locked only to read and to save: its lock must never be held
/// while waiting for the main thread, which takes it when the app closes.
#[tauri::command]
pub async fn set_shortcut(
    app: AppHandle,
    shell: State<'_, Mutex<Shell>>,
    quick: State<'_, Quick>,
    shortcut: String,
) -> Result<String, String> {
    let _one_at_a_time = quick.changing.lock().await;
    if !shortcut.is_empty() {
        parse(&shortcut)?;
    }
    let before = shell.lock().await.shortcut().to_owned();
    let keys = app.global_shortcut();
    let release = |shortcut: &str| {
        if keys.is_registered(shortcut)
            && let Err(problem) = keys.unregister(shortcut)
        {
            tracing::warn!(%problem, "a shortcut was not given back");
        }
    };
    if !before.is_empty() {
        release(&before);
    }
    let mut done = listen(&app, &shortcut);
    if done.is_ok() {
        done = shell.lock().await.save_shortcut(&shortcut);
    }
    if let Err(problem) = done {
        if !shortcut.is_empty() {
            release(&shortcut);
        }
        quick.note(listen(&app, &before).err());
        return Err(problem);
    }
    quick.note(None);
    if shortcut.is_empty() {
        close(&app);
    }
    Ok(shortcut)
}

/// Without a shortcut there is no window yet.
fn open(app: &AppHandle, wake: Option<u8>) -> tauri::Result<Option<uuid::Uuid>> {
    prepare(app)?;
    window(app).map_or(Ok(None), |window| show(app, &window, wake))
}

/// Off the main thread because Windows cannot build a window during a click.
#[tauri::command]
pub async fn open_quick(app: AppHandle, wake: Option<u8>) -> Result<Option<uuid::Uuid>, String> {
    if wake.is_some() && crate::privacy::paused() {
        return Ok(None);
    }
    open(&app, wake).map_err(|error| format!("無法開啟快速對話：{error}"))
}

// This is independent of wake detection. Existing installations must not
// silently start sending follow-up recordings to a hosted dictation service.
#[tauri::command]
pub async fn wake_listen_setting(
    window: WebviewWindow,
    shell: State<'_, Mutex<Shell>>,
    enabled: Option<bool>,
) -> Result<bool, String> {
    if window.label() != "main" {
        return Err("請從主視窗設定語音喚醒".into());
    }
    let shell = shell.lock().await;
    let path = shell.data_dir.join(LISTEN_PREF);
    if let Some(on) = enabled {
        std::fs::create_dir_all(&shell.data_dir)
            .and_then(|()| std::fs::write(&path, if on { b"1" } else { b"0" }))
            .map_err(|_| "無法儲存喚醒後聽寫的設定")?;
        if !on {
            window.state::<Quick>().set_wake(None);
            let _ = window.emit_to(LABEL, "quick-listen-disabled", ());
        }
    }
    Ok(std::fs::read(path).is_ok_and(|value| value == b"1"))
}

/// The main window has actually finished its acknowledgement. A repeated
/// reply index on a later opening cannot authorize this earlier request.
#[tauri::command]
pub async fn finish_quick_wake(
    window: WebviewWindow,
    shell: State<'_, Mutex<Shell>>,
    id: uuid::Uuid,
) -> Result<(), String> {
    if window.label() != "main" {
        return Ok(());
    }
    let shell = shell.lock().await;
    if !crate::privacy::paused()
        && std::fs::read(shell.data_dir.join(LISTEN_PREF)).is_ok_and(|value| value == b"1")
        && window.state::<Quick>().acknowledge(id)
    {
        window
            .emit_to(LABEL, LISTEN_READY, ())
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[tauri::command]
pub fn claim_quick_listen(window: WebviewWindow, quick: State<'_, Quick>) -> bool {
    !crate::privacy::paused()
        && window.label() == LABEL
        && window.is_visible().unwrap_or(false)
        && quick.claim_listen()
}

#[tauri::command]
pub fn get_quick_wake(window: WebviewWindow, quick: State<'_, Quick>) -> Option<u8> {
    if window.label() != LABEL {
        return None;
    }
    quick.wake()
}

#[tauri::command]
pub fn hide_quick(app: AppHandle) -> Result<(), String> {
    hide(&app).map_err(|error| error.to_string())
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
        place::put(&window, PhysicalPosition::new(at.x, top), size, scale)
    };
    window(&app)
        .map_or(Ok(()), resize)
        .map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wake_is_repeatable_only_for_the_current_recent_opening() {
        let quick = Quick::default();
        quick.set_wake(Some(0));
        assert_eq!(quick.wake(), Some(0));
        assert_eq!(quick.wake(), Some(0));
        quick.set_wake(None);
        assert_eq!(quick.wake(), None);
        quick.set_wake(Some(7));
        assert_eq!(quick.wake(), Some(7));
        quick.set_wake(Some(8));
        assert_eq!(quick.wake(), None);
        quick.set_wake(Some(1));
        quick.pending.lock().unwrap().as_mut().unwrap().shown -= WAKE_LIFETIME;
        assert_eq!(quick.wake(), None);
    }

    #[test]
    fn only_a_recent_ack_for_this_opening_allows_one_recording() {
        let quick = Quick::default();
        let stale = quick.set_wake(Some(1)).unwrap();
        let current = quick.set_wake(Some(1)).unwrap();
        assert!(!quick.acknowledge(stale));
        assert!(!quick.claim_listen());
        assert!(quick.acknowledge(current));
        assert!(!quick.acknowledge(current));
        assert!(quick.claim_listen());
        assert!(!quick.claim_listen());
        assert!(!quick.acknowledge(current));
        let hidden = quick.set_wake(Some(1)).unwrap();
        quick.set_wake(None);
        assert!(!quick.acknowledge(hidden));
        let slow = quick.set_wake(Some(2)).unwrap();
        quick.pending.lock().unwrap().as_mut().unwrap().shown -= ACK_LIMIT;
        assert!(!quick.acknowledge(slow));
        let late = quick.set_wake(Some(3)).unwrap();
        assert!(quick.acknowledge(late));
        quick.pending.lock().unwrap().as_mut().unwrap().ready =
            Some(Instant::now() - WAKE_LIFETIME);
        assert!(!quick.claim_listen());
    }

    #[test]
    fn a_short_press_opens_or_closes_and_a_long_one_listens() {
        let mut hold = Hold::default();
        let first = hold.press(false);
        assert_eq!(hold.let_go(), LetGo::Nothing);
        assert!(!hold.starts_talking(first));
        hold.press(true);
        assert!(!hold.starts_talking(first));
        assert_eq!(hold.let_go(), LetGo::Close);
        let long = hold.press(true);
        assert!(hold.starts_talking(long));
        assert_eq!(hold.let_go(), LetGo::StopTalking);
        assert_eq!(hold.let_go(), LetGo::Nothing);
    }
    use crate::prefs::DEFAULT_SHORTCUT;

    #[test]
    fn shortcuts_are_checked_before_use() {
        assert!(parse(DEFAULT_SHORTCUT).is_ok());
        assert!(parse("Alt+KeyL").is_ok());
        assert!(parse("Nonsense+Q").is_err());
        assert!(parse("Space").is_err());
        assert!(parse("Shift+KeyA").is_err());
    }
}
