//! Now and then the character glances at the screen and may say something.
//!
//! It happens only while the character is on the desktop and the user turned it
//! on. A picture goes to the model and is then kept in memory, until the next
//! one, so the settings can show what was sent. It is never written down.

use std::{
    collections::VecDeque,
    sync::Arc,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use base64::{Engine, engine::general_purpose::STANDARD};
use loki_core::slots::{Glimpse, ModelError};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State};
use tokio::sync::{Mutex, Notify};

use crate::{
    avatar,
    prefs::WatchPrefs,
    screen::{self, Sketch},
    shell::Shell,
};

const LOOKED: &str = "watch-looked";
const CHANGED: &str = "watch-changed";
const REMEMBERED: usize = 5;
const MINUTES: std::ops::RangeInclusive<u32> = 1..=120;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", content = "text", rename_all = "snake_case")]
pub enum Outcome {
    Said(String),
    Quiet,
    /// Nothing moved since the last time, so the model was not asked.
    Unchanged,
    Failed(String),
}

#[derive(Debug, Clone, Serialize)]
pub struct Look {
    /// Milliseconds since 1970.
    at: u64,
    took_ms: u64,
    /// The very picture the model got, as a data URL.
    picture: Option<String>,
    outcome: Outcome,
}

#[derive(Default)]
struct Seen {
    look: Option<Look>,
    sketch: Option<Sketch>,
    said: VecDeque<String>,
}

#[derive(Default)]
pub struct Watch {
    /// Held during a look, so two never happen at once.
    seen: Mutex<Seen>,
    last: std::sync::Mutex<Option<Look>>,
    changed: Notify,
}

fn explain(error: &ModelError) -> String {
    match error {
        ModelError::Unreachable { .. } => "連不到模型".into(),
        ModelError::Unauthorized => "需要重新登入，或更換金鑰".into(),
        ModelError::RateLimited { .. } => "模型服務暫時不接受更多請求".into(),
        ModelError::TimedOut { .. } => "模型太久沒有回應".into(),
        ModelError::Rejected { .. } => "模型沒有接受這張截圖，請確認它看得懂圖片".into(),
        _ => "看不懂模型的回應".into(),
    }
}

async fn interval(app: &AppHandle) -> Option<Duration> {
    app.state::<Mutex<Shell>>().lock().await.watching()
}

/// Tells the windows, and the timer, about a setting that may have changed.
pub fn announce(app: &AppHandle, watch: &WatchPrefs) {
    refresh(app);
    if let Err(error) = app.emit(CHANGED, watch) {
        tracing::warn!(%error, "a window missed the new setting");
    }
}

/// Runs as long as the app.
pub async fn run(app: AppHandle) {
    loop {
        let every = interval(&app).await;
        let watch = app.state::<Watch>();
        tokio::select! {
            // A new setting starts the wait again.
            () = watch.changed.notified() => continue,
            () = tokio::time::sleep(every.unwrap_or_default()), if every.is_some() => {}
        }
        look(&app, false).await;
    }
}

/// The avatar appeared or left.
pub fn refresh(app: &AppHandle) {
    app.state::<Watch>().changed.notify_one();
}

async fn look(app: &AppHandle, is_asked_for: bool) -> Look {
    let watch = app.state::<Watch>();
    let mut seen = watch.seen.lock().await;
    let started = Instant::now();
    let at = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| time.as_millis() as u64);
    let (picture, mut outcome) = glance(app, &mut seen, is_asked_for).await;
    // Turned off while the model was thinking.
    if !is_allowed(app, is_asked_for).await {
        outcome = Outcome::Quiet;
    }
    if let Outcome::Said(remark) = &outcome {
        seen.said.push_back(remark.clone());
        if seen.said.len() > REMEMBERED {
            seen.said.pop_front();
        }
    }
    let look = Look {
        at,
        took_ms: started.elapsed().as_millis() as u64,
        // An unchanged screen still looks like the last picture.
        picture: picture.or_else(|| seen.look.take().and_then(|look| look.picture)),
        outcome,
    };
    seen.look = Some(look.clone());
    *watch
        .last
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(look.clone());
    if let Err(error) = app.emit(LOOKED, &look) {
        tracing::warn!(%error, "a remark was not heard");
    }
    look
}

/// A look that waited its turn may come after the user said stop.
async fn is_allowed(app: &AppHandle, is_asked_for: bool) -> bool {
    is_asked_for || interval(app).await.is_some()
}

async fn glance(app: &AppHandle, seen: &mut Seen, is_asked_for: bool) -> (Option<String>, Outcome) {
    if !is_allowed(app, is_asked_for).await {
        return (None, Outcome::Quiet);
    }
    let onlooker = match app.state::<Mutex<Shell>>().lock().await.onlooker() {
        Ok(onlooker) => Arc::clone(&onlooker),
        Err(problem) => return (None, Outcome::Failed(problem)),
    };
    let (spot, shade) = (avatar::spot(app), avatar::shade(app));
    let shot = tauri::async_runtime::spawn_blocking(move || screen::capture(spot, shade)).await;
    let shot = match shot {
        Ok(Ok(shot)) => shot,
        Ok(Err(problem)) => return (None, Outcome::Failed(problem)),
        Err(error) => {
            tracing::error!(%error, "the screenshot failed");
            return (None, Outcome::Failed("無法截取畫面".into()));
        }
    };
    let is_same = seen
        .sketch
        .as_ref()
        .is_some_and(|sketch| sketch.is_like(&shot.sketch));
    if is_same && !is_asked_for {
        return (None, Outcome::Unchanged);
    }
    if !is_allowed(app, is_asked_for).await {
        return (None, Outcome::Quiet);
    }
    let picture = format!("data:image/jpeg;base64,{}", STANDARD.encode(&shot.jpeg));
    let glimpse = Glimpse {
        jpeg: shot.jpeg,
        said: seen.said.iter().cloned().collect(),
    };
    let outcome = match onlooker.remark(&glimpse).await {
        Ok(Some(remark)) => Outcome::Said(remark),
        Ok(None) => Outcome::Quiet,
        Err(error) => {
            tracing::warn!(%error, "no remark");
            return (Some(picture), Outcome::Failed(explain(&error)));
        }
    };
    // Only what the model has really seen counts as seen.
    seen.sketch = Some(shot.sketch);
    (Some(picture), outcome)
}

#[tauri::command]
pub async fn set_watch(
    app: AppHandle,
    shell: State<'_, Mutex<Shell>>,
    watch: WatchPrefs,
) -> Result<WatchPrefs, String> {
    let next = WatchPrefs {
        every_minutes: watch.every_minutes.clamp(*MINUTES.start(), *MINUTES.end()),
        model: watch.model.trim().to_owned(),
        ..watch
    };
    let was_enabled = {
        let mut shell = shell.lock().await;
        let was_enabled = shell.watch().enabled;
        shell.save_watch(next.clone())?;
        was_enabled
    };
    if next.enabled && !was_enabled {
        screen::ask_permission();
    }
    announce(&app, &next);
    Ok(next)
}

/// One look right away, even at a screen that did not change.
#[tauri::command]
pub async fn look_now(app: AppHandle) -> Result<Look, String> {
    screen::ask_permission();
    Ok(look(&app, true).await)
}

#[tauri::command]
pub fn last_look(watch: State<'_, Watch>) -> Option<Look> {
    watch
        .last
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone()
}
