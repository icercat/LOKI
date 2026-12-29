//! Now and then the character glances at the screen and may say something.
//!
//! It happens only while the character is on the desktop and the user turned it
//! on. Only a delivered automatic remark keeps its capture as an attachment.
//! Manual, quiet and skipped previews stay in memory.

use std::{
    collections::VecDeque,
    hash::{DefaultHasher, Hash, Hasher},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use base64::{Engine, engine::general_purpose::STANDARD};
use loki_core::slots::{Glimpse, ScreenDecision as Decision, ScreenReport};
use loki_server::forms::look::explain;
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State};
use tokio::sync::{Mutex, Notify, oneshot};
use uuid::Uuid;

use crate::{
    avatar,
    prefs::WatchPrefs,
    screen::{self, Sketch},
    shell::{Shell, Viewer},
};

const LOOKED: &str = "watch-looked";
const CHANGED: &str = "watch-changed";
const ERRAND: &str = "watch-errand";
/// Longer than a host waits for its model, and than the window waits for the host.
const HOST_TIMEOUT: Duration = Duration::from_secs(140);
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
    /// The current capture, even when too similar to send for inference.
    picture: Option<String>,
    outcome: Outcome,
    debug: DebugLook,
}

#[derive(Debug, Clone, Serialize)]
struct Rating {
    at: i64,
    score: Option<u32>,
    threshold: Option<u32>,
    decision: Decision,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct DebugLook {
    ratings: VecDeque<Rating>,
    manual: bool,
    route: &'static str,
    model: String,
    frames: usize,
    capture_ms: u64,
    request_ms: Option<u64>,
    report: ScreenReport,
    archive_error: Option<String>,
    picture_id: Option<String>,
    previous_picture_id: Option<String>,
    captured_at: Option<i64>,
}

/// The remark, if there is one, or why nobody could look.
type Answer = Result<ScreenReport, String>;

/// A picture for the model of a remote host. The main window hands it over,
/// because it is the one with a connection.
#[derive(Serialize)]
struct Errand {
    id: String,
    /// The host it is for.
    url: String,
    /// A JPEG in Base64.
    picture: String,
    lively: bool,
    threshold: u32,
    commentary: Vec<loki_core::slots::Commentary>,
    game: bool,
    game_title: String,
    model: String,
    /// `None` when the user asked for this look.
    service: Option<String>,
}

/// Only the Client needs to recognize a repeated line. Never put old text into
/// a new prompt or a remote request, even if the user is on an older Server.
#[derive(Default)]
pub(crate) struct RecentRemarks(VecDeque<(Instant, u64)>);

impl RecentRemarks {
    fn key(line: &str) -> Option<u64> {
        let normalized: String = line
            .chars()
            .filter(|c| c.is_alphanumeric())
            .flat_map(char::to_lowercase)
            .collect();
        if normalized.is_empty() {
            return None;
        }
        let mut hash = DefaultHasher::new();
        normalized.hash(&mut hash);
        Some(hash.finish())
    }

    pub(crate) fn contains(&self, line: &str) -> bool {
        Self::key(line).is_some_and(|key| self.contains_at(key, Instant::now()))
    }

    fn contains_at(&self, key: u64, now: Instant) -> bool {
        self.0.iter().any(|(at, previous)| {
            *previous == key && now.duration_since(*at) < Duration::from_secs(600)
        })
    }

    fn accept(&mut self, line: &str, manual: bool, now: Instant) -> bool {
        if manual {
            return true;
        }
        let Some(key) = Self::key(line) else {
            return false;
        };
        if self.contains_at(key, now) {
            return false;
        }
        self.0.push_back((now, key));
        if self.0.len() > REMEMBERED {
            self.0.pop_front();
        }
        true
    }
}

#[derive(Default)]
struct Seen {
    attention: loki_core::attention::Attention,
    source: Option<WatchPrefs>,
    host: String,
    last_picture_id: Option<String>,
    ratings: VecDeque<Rating>,
    sketch: Option<Sketch>,
    recent: RecentRemarks,
}

#[derive(Default)]
pub struct Watch {
    /// Held during a look, so two never happen at once.
    seen: Mutex<Seen>,
    last_prank: std::sync::Mutex<Option<Instant>>,
    last: std::sync::Mutex<Option<Look>>,
    /// The errand the main window is on.
    errand: std::sync::Mutex<Option<(String, oneshot::Sender<Answer>)>>,
    changed: Notify,
    cue: Notify,
}

#[cfg(windows)]
impl Watch {
    pub fn update_idle(&self) -> bool {
        self.seen.try_lock().is_ok()
            && self
                .errand
                .try_lock()
                .is_ok_and(|pending| pending.is_none())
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

fn next_delay(game: bool, cooldown: Duration, last: Option<&Outcome>) -> Duration {
    if game && !matches!(last, Some(Outcome::Said(_) | Outcome::Failed(_))) {
        return Duration::from_secs(15);
    }
    cooldown
}

type Buffered = (WatchPrefs, Result<Option<screen::Shot>, String>);

/// A cue is only a timestamp. No audio crosses the webview boundary.
#[tauri::command]
pub fn game_cue(window: tauri::WebviewWindow, watch: State<'_, Watch>) {
    if window.label() == "main" {
        watch.cue.notify_one();
    }
}

fn listen(app: &AppHandle, enabled: bool) {
    let _ = app.emit_to("main", "game-listening", enabled);
}

async fn follow_game(app: &AppHandle, prefs: WatchPrefs, target: [u32; 2]) {
    let watch = app.state::<Watch>();
    let generation = screen::generation();
    let mut frames = VecDeque::with_capacity(7);
    let mut last = Instant::now();
    let mut cue = None;
    let mut next = Instant::now() + Duration::from_secs(6);
    let mut ready = Instant::now();
    let mut listening = false;
    let mut tick = tokio::time::interval(Duration::from_millis(400));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        tokio::select! {
            biased;
            ()=watch.changed.notified()=>break,
            ()=watch.cue.notified()=>{
                if listening && frames.len()>=5 && Instant::now()>=ready {cue=Some(Instant::now());}
                continue
            }
            _=tick.tick()=>{}
        }
        let now = Instant::now();
        if now < ready {
            continue;
        }
        if now.duration_since(last) > Duration::from_millis(900) {
            frames.clear();
            cue = None;
        }
        last = now;
        let frame = tauri::async_runtime::spawn_blocking(move || screen::game_frame(target))
            .await
            .unwrap_or_else(|_| Err("無法擷取遊戲視窗".into()));
        let active = matches!(frame, Ok(Some(_))) && prefs.on_shout;
        if active != listening {
            listen(app, active);
            listening = active;
        }
        let supplied = match frame {
            Ok(None) => {
                frames.clear();
                cue = None;
                continue;
            }
            Err(problem) => Err(problem),
            Ok(Some(picture)) => {
                if frames.back().is_some_and(|f: &image::DynamicImage| {
                    f.width() != picture.width() || f.height() != picture.height()
                }) {
                    frames.clear();
                    cue = None;
                }
                if frames.len() == 7 {
                    frames.pop_front();
                }
                frames.push_back(picture);
                let called =
                    cue.is_some_and(|t: Instant| t.elapsed() >= Duration::from_millis(250));
                if frames.len() < 7 || (!called && (!prefs.lively || now < next)) {
                    continue;
                }
                cue = None;
                next = now + Duration::from_secs(10);
                let recent = frames.drain(..).collect::<Vec<_>>();
                // A shout can come after the player has paused on the results page.
                let include_still =
                    called && loki_core::games::draw_rules(&prefs.game_title).is_some();
                match tauri::async_runtime::spawn_blocking(move || {
                    screen::recent(&recent, include_still)
                })
                .await
                {
                    Ok(Ok(None)) => continue,
                    Ok(result) => result,
                    Err(_) => Err("無法處理遊戲畫面".into()),
                }
            }
        };
        if listening {
            listen(app, false);
            listening = false;
        }
        frames.clear();
        cue = None;
        if generation != screen::generation()
            || !is_allowed(app, false).await
            || app.state::<Mutex<Shell>>().lock().await.watch() != &prefs
        {
            break;
        }
        let result = look(app, false, Some((prefs.clone(), supplied)), generation).await;
        let rest = match result.outcome {
            Outcome::Said(_) => prefs.game_cooldown,
            Outcome::Failed(_) => 30,
            _ => 3,
        };
        ready = Instant::now() + Duration::from_secs(u64::from(rest));
    }
    listen(app, false);
}

/// Runs as long as the app.
pub async fn run(app: AppHandle) {
    loop {
        let watch = app.state::<Watch>();
        if screen::paused() {
            watch.changed.notified().await;
            continue;
        }
        let every = {
            let shell = app.state::<Mutex<Shell>>();
            let shell = shell.lock().await;
            let prefs = shell.watch();
            if shell.watching().is_some()
                && prefs.game
                && (prefs.lively || prefs.on_shout)
                && let Some(target) = prefs.target
            {
                let prefs = prefs.clone();
                drop(shell);
                follow_game(&app, prefs, target).await;
                continue;
            }
            shell.watching().map(|cooldown| {
                let last = watch
                    .last
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                next_delay(
                    shell.watch().game,
                    cooldown,
                    last.as_ref().map(|look| &look.outcome),
                )
            })
        };
        tokio::select! {
            // A new setting starts the wait again.
            () = watch.changed.notified() => continue,
            () = tokio::time::sleep(every.unwrap_or_default()), if every.is_some() => {}
        }
        look(&app, false, None, screen::generation()).await;
    }
}

/// The avatar appeared or left.
pub fn refresh(app: &AppHandle) {
    app.state::<Watch>().changed.notify_one();
}

async fn look(
    app: &AppHandle,
    is_asked_for: bool,
    buffered: Option<Buffered>,
    generation: u64,
) -> Look {
    let watch = app.state::<Watch>();
    let mut seen = watch.seen.lock().await;
    let started = Instant::now();
    let at = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| time.as_millis() as u64);
    let mut debug = DebugLook {
        manual: is_asked_for,
        report: ScreenReport::quiet(Decision::Unfocused),
        ..Default::default()
    };
    let (picture, mut outcome) = glance(
        app,
        &mut seen,
        is_asked_for,
        buffered,
        &mut debug,
        generation,
    )
    .await;
    // A panel could have opened AND closed while inference was running.
    // Do not publish stale results or store even the previous preview.
    let Some(publish) = screen::finish_if_current(generation) else {
        return Look {
            at,
            took_ms: started.elapsed().as_millis() as u64,
            picture: None,
            outcome: if is_asked_for {
                Outcome::Failed("查看期間開啟了直播聊天室，請重新查看".into())
            } else {
                Outcome::Quiet
            },
            debug: DebugLook {
                manual: is_asked_for,
                report: ScreenReport::quiet(Decision::Changed),
                ..Default::default()
            },
        };
    };
    if matches!(outcome, Outcome::Failed(_)) {
        debug.report.decision = Decision::Failed;
    }
    if matches!(outcome, Outcome::Unchanged) {
        debug.report.decision = Decision::Unchanged;
    }
    if is_asked_for && matches!(outcome, Outcome::Quiet | Outcome::Unchanged) {
        outcome = Outcome::Failed(
            match debug.report.decision {
                Decision::Empty => "模型回傳了空白正文，請確認模型支援看圖。",
                Decision::ThinkingOnly => "模型只回傳思考，請關閉思考或換用其他看圖模型。",
                Decision::InvalidFormat => "模型沒有提供可用的描述，請重試或換用其他看圖模型。",
                Decision::Changed => "查看期間設定已改變，請重新查看。",
                _ => "未收到畫面描述。若連線至舊版伺服器，請將伺服器更新至 0.3.11。",
            }
            .into(),
        );
    }
    // Turned off while the model was thinking.
    if !is_allowed(app, is_asked_for).await {
        debug.report.decision = Decision::Disabled;
        outcome = Outcome::Quiet;
    }
    if let Outcome::Said(text) = &outcome {
        if !seen.recent.accept(text, is_asked_for, Instant::now()) {
            debug.report.decision = Decision::Duplicate;
            outcome = Outcome::Quiet;
        } else if !is_asked_for {
            seen.attention.reacted(Instant::now());
        }
    }
    if !is_asked_for && let (Outcome::Said(text), Some(photo)) = (&outcome, &picture) {
        if app.state::<Mutex<Shell>>().lock().await.seeing_host() != seen.host {
            debug.report.decision = Decision::Changed;
            outcome = Outcome::Quiet;
        } else if let Err(problem) =
            app.state::<crate::archive::Archive>()
                .keep(&seen.host, text, photo, &debug.report)
        {
            debug.archive_error = Some(problem);
        }
    }
    if !is_asked_for && let Some(at) = debug.captured_at {
        seen.ratings.push_front(Rating {
            at,
            score: debug.report.score,
            threshold: debug.report.threshold,
            decision: debug.report.decision,
        });
        seen.ratings.truncate(12);
    }
    debug.ratings.clone_from(&seen.ratings);
    let look = Look {
        at,
        took_ms: started.elapsed().as_millis() as u64,
        picture,
        outcome,
        debug,
    };
    *watch
        .last
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(look.clone());
    if let Err(error) = app.emit(LOOKED, &look) {
        tracing::warn!(%error, "a remark was not heard");
    }
    drop(publish);
    if !is_asked_for && matches!(look.outcome, Outcome::Said(_)) {
        let avatar = app.state::<Mutex<Shell>>().lock().await.avatar();
        if avatar.pranks && avatar.shown {
            let mut last = watch
                .last_prank
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if last.is_none_or(|at| at.elapsed() >= Duration::from_secs(600)) {
                *last = Some(Instant::now());
                let handle = app.clone();
                tauri::async_runtime::spawn(async move { crate::prank::play(&handle).await });
            }
        }
    }
    look
}

/// A look that waited its turn may come after the user said stop.
async fn is_allowed(app: &AppHandle, is_asked_for: bool) -> bool {
    !screen::paused() && (is_asked_for || interval(app).await.is_some())
}

async fn ask_host(app: &AppHandle, errand: Errand) -> Answer {
    let (send, answered) = oneshot::channel();
    *app.state::<Watch>()
        .errand
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Some((errand.id.clone(), send));
    app.emit_to("main", ERRAND, &errand)
        .map_err(|error| format!("無法把截圖交給主視窗：{error}"))?;
    match tokio::time::timeout(HOST_TIMEOUT, answered).await {
        Ok(Ok(answer)) => answer,
        _ => Err("伺服器太久沒有回應".into()),
    }
}

async fn still_current(app: &AppHandle, prefs: &WatchPrefs) -> bool {
    if prefs.game {
        let Some(target) = prefs.target else {
            return false;
        };
        if !tauri::async_runtime::spawn_blocking(move || screen::game_active(target))
            .await
            .unwrap_or(false)
        {
            return false;
        }
    }
    app.state::<Mutex<Shell>>().lock().await.watch() == prefs
}

/// A figure in a chat transcript is not a live disk reading. Catch strong
/// claims even when a small model ignores the grounding instructions.
fn ungrounded_in_chat(text: &str) -> bool {
    let words: String = text
        .to_lowercase()
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    let disk = words.contains("槽")
        || words.contains("磁碟")
        || words.contains("硬碟")
        || words.contains("硬盘")
        || words.contains("硬碟空間");
    let quantity = words
        .as_bytes()
        .windows(2)
        .any(|pair| pair[0].is_ascii_digit() && matches!(pair[1], b'g' | b't' | b'm'));
    (disk && quantity)
        || [
            "你剛把",
            "你剛剛把",
            "你已經把",
            "你刚把",
            "你刚刚把",
            "你已经把",
            "youjustmoved",
            "youjustdeleted",
        ]
        .iter()
        .any(|phrase| words.contains(phrase))
}

async fn glance(
    app: &AppHandle,
    seen: &mut Seen,
    is_asked_for: bool,
    buffered: Option<Buffered>,
    debug: &mut DebugLook,
    generation: u64,
) -> (Option<String>, Outcome) {
    if generation != screen::generation() || !is_allowed(app, is_asked_for).await {
        return (None, Outcome::Quiet);
    }
    let shell = app.state::<Mutex<Shell>>();
    let shell = shell.lock().await;
    let prefs = shell.watch().clone();
    let host = shell.seeing_host().to_owned();
    let viewer = match shell.viewer() {
        Ok(viewer) => viewer,
        Err(problem) => return (None, Outcome::Failed(problem)),
    };
    drop(shell);
    debug.route = match &viewer {
        Viewer::Here(_) => "embedded",
        Viewer::Host { .. } => "server",
        Viewer::LocalVision => "local",
    };
    debug.model = if prefs.local_vision {
        "Qwen3-VL 4B Q4_K_M".into()
    } else {
        prefs.model.clone()
    };
    if seen.source.as_ref() != Some(&prefs) || seen.host != host {
        *seen = Seen {
            source: Some(prefs.clone()),
            host,
            ..Seen::default()
        };
    }
    let (spot, shade) = (avatar::spot(app), avatar::shade(app));
    if is_asked_for && prefs.game {
        return (None, Outcome::Failed("請切回已指定的遊戲視窗".into()));
    }
    let capture_start = Instant::now();
    let focus = if !is_asked_for && !prefs.game {
        tauri::async_runtime::spawn_blocking(screen::foreground)
            .await
            .ok()
            .flatten()
    } else {
        None
    };
    let masks = if !prefs.game && !is_asked_for {
        screen::own_windows(app, spot)
    } else {
        Vec::new()
    };
    let shot = if let Some((source, shot)) = buffered {
        if source != prefs {
            return (None, Outcome::Quiet);
        }
        Ok(shot)
    } else {
        tauri::async_runtime::spawn_blocking(move || {
            if prefs.game {
                let target = prefs.target.ok_or("請先選擇遊戲視窗")?;
                screen::game_strip(target)
            } else {
                screen::capture(spot, shade, &masks).map(Some)
            }
        })
        .await
    };
    let shot = match shot {
        Ok(Ok(Some(shot))) => shot,
        Ok(Ok(None)) => return (None, Outcome::Quiet),
        Ok(Err(problem)) => return (None, Outcome::Failed(problem)),
        Err(error) => {
            tracing::error!(%error, "the screenshot failed");
            return (None, Outcome::Failed("無法截取畫面".into()));
        }
    };
    debug.captured_at = Some(loki_core::now_ms());
    let id = loki_core::slots::picture_id(&shot.jpeg);
    debug.previous_picture_id = seen.last_picture_id.replace(id.clone());
    debug.picture_id = Some(id);
    debug.frames = if prefs.local_vision {
        shot.frames.len().max(1)
    } else {
        1
    };
    debug.capture_ms = capture_start.elapsed().as_millis() as u64;
    let is_same = seen
        .sketch
        .as_ref()
        .is_some_and(|sketch| sketch.is_like(&shot.sketch));
    if !is_allowed(app, is_asked_for).await {
        return (None, Outcome::Quiet);
    }
    if !still_current(app, &prefs).await || generation != screen::generation() {
        debug.report.decision = Decision::Changed;
        return (None, Outcome::Quiet);
    }
    let encoded = STANDARD.encode(&shot.jpeg);
    let picture = format!("data:image/jpeg;base64,{encoded}");
    if is_same && !is_asked_for {
        seen.attention.unchanged();
        return (Some(picture), Outcome::Unchanged);
    }
    let commentary = seen
        .attention
        .choose(&prefs.commentary, prefs.game, Instant::now());
    let started_waiting = Instant::now();
    let answer = match viewer {
        Viewer::LocalVision => {
            crate::vision::look(&shot, &prefs, is_asked_for, &seen.recent, &commentary).await
        }
        Viewer::Here(onlooker) if is_asked_for => onlooker
            .describe_screen(&shot.jpeg)
            .await
            .map_err(|error| explain(&error)),
        Viewer::Here(onlooker) => {
            let glimpse = Glimpse {
                lively: prefs.lively,
                threshold: Some(prefs.minimum_score()),
                audience: prefs.game.then(loki_server::audience::live).flatten(),
                jpeg: shot.jpeg,
                said: Vec::new(),
                commentary,
                game: prefs.game,
                game_title: prefs.game_title.clone(),
            };
            let remark = onlooker.observe(&glimpse).await;
            remark.map_err(|error| explain(&error))
        }
        Viewer::Host {
            url,
            model,
            service,
        } => {
            let errand = Errand {
                lively: prefs.lively,
                threshold: prefs.minimum_score(),
                id: Uuid::new_v4().to_string(),
                url,
                picture: encoded,
                commentary,
                game: prefs.game,
                game_title: prefs.game_title.clone(),
                model,
                service: (!is_asked_for).then_some(service),
            };
            ask_host(app, errand).await
        }
    };
    debug.request_ms = Some(started_waiting.elapsed().as_millis() as u64);
    // Even an obsolete reply may have a useful score. Never log its text.
    if let Ok(report) = &answer {
        debug.report.score = report.score;
        debug.report.threshold = report.threshold;
    }
    if generation != screen::generation()
        || !still_current(app, &prefs).await
        || (focus.is_some()
            && tauri::async_runtime::spawn_blocking(screen::foreground)
                .await
                .ok()
                .flatten()
                != focus)
    {
        debug.report.decision = Decision::Changed;
        return (None, Outcome::Quiet);
    }
    let answer = answer.map(|mut report| {
        let mut text = report.remark.take();
        if !is_asked_for && let Some(score) = report.score {
            // A previous server can supply its old cutoff. Enforce a stricter
            // local preference too, but never resurrect text it discarded.
            if score < prefs.minimum_score() {
                report.threshold = Some(prefs.minimum_score());
                report.decision = Decision::BelowThreshold;
                text = None;
            }
        }
        if text.is_some() && report.decision == Decision::Legacy {
            report.characters = text.as_ref().map(|s| s.chars().count());
        }
        debug.report = report;
        text
    });
    // Late reactions to a past round are confusing.
    if !is_asked_for && started_waiting.elapsed() > Duration::from_secs(30) && answer.is_ok() {
        debug.report.decision = Decision::Late;
        return (Some(picture), Outcome::Quiet);
    }
    let outcome = match answer {
        Ok(Some(remark)) if focus.is_some_and(|w| w.discussion) && ungrounded_in_chat(&remark) => {
            debug.report.decision = Decision::QuotedText;
            Outcome::Quiet
        }
        Ok(Some(remark)) => Outcome::Said(remark),
        Ok(None) => Outcome::Quiet,
        Err(problem) => {
            tracing::warn!(%problem, "no remark");
            return (Some(picture), Outcome::Failed(problem));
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
    if watch.game && watch.enabled && watch.target.is_none() {
        return Err("請先選擇遊戲視窗".into());
    }
    let next = WatchPrefs {
        game_cooldown: watch.game_cooldown.clamp(10, 120),
        threshold: watch.threshold.map(|score| score.min(10)),
        on_shout: watch.on_shout && watch.game,
        every_minutes: watch.every_minutes.clamp(*MINUTES.start(), *MINUTES.end()),
        model: watch.model.trim().to_owned(),
        ..watch
    };
    let (was_enabled, next) = {
        let mut shell = shell.lock().await;
        let was_enabled = shell.watch().enabled;
        shell.save_watch(next)?;
        (was_enabled, shell.watch().clone())
    };
    if next.enabled && !was_enabled {
        screen::ask_permission();
    }
    announce(&app, &next);
    if !next.enabled || !next.local_vision {
        crate::vision::release().await;
    }
    Ok(next)
}

/// One look right away, even at a screen that did not change.
#[tauri::command]
pub async fn look_now(app: AppHandle) -> Result<Look, String> {
    if screen::paused() {
        return Err(screen::PAUSED.into());
    }
    screen::ask_permission();
    Ok(look(&app, true, None, screen::generation()).await)
}

impl Watch {
    pub(crate) fn clear_archived_preview(&self) {
        self.last
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take_if(|look| !look.debug.manual && matches!(look.outcome, Outcome::Said(_)));
    }
}

#[tauri::command]
pub fn last_look(watch: State<'_, Watch>) -> Option<Look> {
    watch
        .last
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone()
}

/// What came of an errand. An answer to an earlier one counts for nothing.
#[tauri::command]
pub fn answer_look(
    watch: State<'_, Watch>,
    id: String,
    report: Option<ScreenReport>,
    problem: Option<String>,
) {
    let mut errand = watch
        .errand
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some((_, send)) = errand.take_if(|(known, _)| *known == id) {
        let _ = send.send(problem.map_or_else(|| Ok(report.unwrap_or_default()), Err));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chat_example_does_not_prove_a_disk_operation() {
        assert!(ungrounded_in_chat("你剛把 H 槽模型補齊"));
        assert!(ungrounded_in_chat("D 槽的 150 GB 夠你用了！"));
        assert!(!ungrounded_in_chat("看起來你們在討論要怎麼保留截圖。"));
    }

    #[test]
    fn only_auto_remarks_enter_the_short_lived_duplicate_filter() {
        let mut recent = RecentRemarks::default();
        let start = Instant::now();
        assert!(recent.accept("D 槽還有 150 GB", true, start));
        assert!(recent.0.is_empty());
        assert!(recent.accept("這次跳得真準！", false, start));
        assert!(!recent.accept("這次跳得真準", false, start));
        assert!(recent.accept("這次跳得真準", true, start));
        assert!(!recent.accept(" ... ", false, start));

        // A fresh Windows runner may have less than ten minutes of uptime.
        // Move the observation forward instead of backdating the recorded instant.
        let before = start + Duration::from_secs(599);
        let expiry = start + Duration::from_secs(600);
        assert!(!recent.accept("這次跳得真準", false, before));
        assert!(recent.accept("這次跳得真準", false, expiry));
        for i in 0..10 {
            assert!(recent.accept(&i.to_string(), false, expiry));
        }
        assert_eq!(recent.0.len(), REMEMBERED);
        assert!(!recent.contains("這次跳得真準"));
    }

    #[test]
    fn game_checks_slow_down_after_remarks_and_errors() {
        let delay = Duration::from_secs(120);
        for outcome in [Outcome::Quiet, Outcome::Unchanged] {
            assert_eq!(
                next_delay(true, delay, Some(&outcome)),
                Duration::from_secs(15)
            );
            assert_eq!(next_delay(false, delay, Some(&outcome)), delay);
        }
        for outcome in [
            Outcome::Said("好球".into()),
            Outcome::Failed("連線失敗".into()),
        ] {
            assert_eq!(next_delay(true, delay, Some(&outcome)), delay);
        }
    }
}
