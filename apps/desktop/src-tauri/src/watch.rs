//! Now and then the character glances at the screen and may say something.
//!
//! It happens only while the character is on the desktop and the user turned it
//! on. Only a delivered automatic remark keeps its capture as an attachment.
//! Manual, quiet and skipped previews stay in memory.

mod feedback;

use std::{
    collections::VecDeque,
    hash::{DefaultHasher, Hash, Hasher},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use base64::{Engine, engine::general_purpose::STANDARD};
use feedback::{Candidate, Kind, Owner, Preference, Rules};
use loki_core::slots::{Glimpse, ScreenDecision as Decision, ScreenReport};
use loki_server::forms::look::explain;
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State};
use tokio::sync::{Mutex, Notify, oneshot};
use uuid::Uuid;

use crate::{
    avatar,
    prefs::WatchPrefs,
    privacy,
    screen::{self, Sketch},
    shell::{Shell, Viewer},
};

const LOOKED: &str = "watch-looked";
const CHANGED: &str = "watch-changed";
const ERRAND: &str = "watch-errand";
const PREFERENCES_CHANGED: &str = "remark-preferences-changed";
// Longer than the ordinary 10–40 s bubble, with room for speech playback.
const REVIEW_TIME: Duration = Duration::from_secs(60);
const STALE: &str = "這則搭話已失效";
/// Longer than a host waits for its model, and than the window waits for the host.
const HOST_TIMEOUT: Duration = Duration::from_secs(140);
const REMEMBERED: usize = 5;
const MINUTES: std::ops::RangeInclusive<u32> = 1..=120;
const INTERRUPTED: &str = "查看期間隱私狀態已變更，請重新查看。";

/// Follow both the Scroll Lock switch and the independent audience-panel guard.
/// Capture these before waiting for a timer, lock or the first frame of a game.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Cycle {
    epoch: u64,
    generation: u64,
}

impl Cycle {
    fn now() -> Self {
        Self {
            epoch: privacy::epoch(),
            generation: screen::generation(),
        }
    }

    fn current(self) -> bool {
        !privacy::paused() && !screen::paused() && self == Self::now()
    }

    async fn foreground(self) -> Option<screen::Foreground> {
        tauri::async_runtime::spawn_blocking(move || {
            self.current().then(screen::foreground).flatten()
        })
        .await
        .ok()
        .flatten()
    }

    /// Dropping a blocking task's handle does not stop a queued capture.
    async fn capture<T: Send + 'static>(
        self,
        work: impl FnOnce() -> Result<Option<T>, String> + Send + 'static,
    ) -> Result<Option<T>, String> {
        tauri::async_runtime::spawn_blocking(move || {
            if !self.current() {
                return Ok(None);
            }
            let result = work();
            if self.current() { result } else { Ok(None) }
        })
        .await
        .map_err(|_| "無法截取畫面".to_owned())?
    }
}

/// Cancellation wins when a reply and a switch are ready on the same poll.
async fn interruptible<T>(
    changed: impl Future<Output = ()>,
    work: impl Future<Output = T>,
) -> Option<T> {
    tokio::select! {
        biased;
        () = changed => None,
        result = work => Some(result),
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", content = "text", rename_all = "snake_case")]
pub enum Outcome {
    Said(String),
    Quiet,
    /// Nothing moved since the last time, so the model was not asked.
    Unchanged,
    Deferred(String),
    Failed(String),
}

#[derive(Debug, Clone, Serialize)]
pub struct Look {
    #[serde(skip_serializing_if = "Option::is_none")]
    feedback_id: Option<String>,
    /// A webview may receive a queued event after a pause and resume.
    epoch: u64,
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
    #[serde(skip_serializing_if = "Option::is_none")]
    filtered: Option<Kind>,
    at: i64,
    score: Option<u32>,
    threshold: Option<u32>,
    decision: Decision,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct DebugLook {
    #[serde(skip_serializing_if = "Option::is_none")]
    filtered: Option<Kind>,
    ratings: VecDeque<Rating>,
    // Local permission for desktop reactions, never an instruction from the model.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    commentary: Vec<loki_core::slots::Commentary>,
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
type Answer = Result<ScreenReport, Outcome>;

/// A picture for the model of a remote host. The main window hands it over,
/// because it is the one with a connection.
#[derive(Serialize)]
struct Errand {
    id: String,
    epoch: u64,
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
    cycle: Cycle,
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
    last: std::sync::Mutex<Option<Arc<Look>>>,
    revision: AtomicU64,
    // A quiet check may replace the preview while the bubble is still visible.
    review: std::sync::Mutex<Option<Review>>,
    /// The errand the main window is on.
    errand: std::sync::Mutex<Option<Pending>>,
    changed: Notify,
    cue: Notify,
}

struct Pending {
    id: String,
    cycle: Cycle,
    send: oneshot::Sender<Answer>,
}

/// Only this in-memory draft can be archived. Cancellation drops it, including
/// its capture. Never enqueue a caption before the user can mark it wrong.
struct Review {
    cycle: Cycle,
    owner: Owner,
    game: Option<String>,
    candidate: Candidate,
    look: Arc<Look>,
    deadline: Instant,
}

impl Review {
    fn archive(&self, app: &AppHandle, host: &str) {
        let (Outcome::Said(text), Some(photo)) = (&self.look.outcome, &self.look.picture) else {
            return;
        };
        if !self.cycle.current() {
            return;
        }
        let error = app
            .state::<crate::archive::Archive>()
            .keep(host, text, photo, &self.look.debug.report)
            .err()
            .map(|_| "無法儲存主動搭話截圖");
        let _ = app.emit_to("main", "watch-archive-ready", error);
    }
}

impl Watch {
    fn replace_review(&self, next: Option<Review>) -> Option<Review> {
        std::mem::replace(
            &mut *self
                .review
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
            next,
        )
    }

    fn take_review(&self, id: &str, cycle: Cycle, now: Instant, timeout: bool) -> Option<Review> {
        self.review
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take_if(|r| {
                r.look.feedback_id.as_deref() == Some(id)
                    && r.cycle == cycle
                    && (now >= r.deadline) == timeout
            })
    }

    fn take_errand(&self, id: &str) -> Option<Pending> {
        self.errand
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take_if(|pending| pending.id == id)
    }
}

/// Clear a cancelled, timed-out or undeliverable request, including on future drop.
struct Waiting<'a> {
    watch: &'a Watch,
    id: &'a str,
}

impl Drop for Waiting<'_> {
    fn drop(&mut self) {
        drop(self.watch.take_errand(self.id));
    }
}

#[cfg(windows)]
impl Watch {
    pub fn update_idle(&self) -> bool {
        self.seen.try_lock().is_ok()
            && self.review.try_lock().is_ok_and(|draft| draft.is_none())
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
    // A host change can also be a new pairing at the very same URL.
    app.state::<Watch>()
        .last
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .take();
    refresh(app);
    if let Err(error) = app.emit(CHANGED, watch) {
        tracing::warn!(%error, "a window missed the new setting");
    }
}

fn next_delay(game: bool, cooldown: Duration, last: Option<&Outcome>) -> Duration {
    if game && matches!(last, Some(Outcome::Deferred(_))) {
        return Duration::from_secs(30);
    }
    if game && !matches!(last, Some(Outcome::Said(_) | Outcome::Failed(_))) {
        return Duration::from_secs(15);
    }
    cooldown
}

type Buffered = (WatchPrefs, Result<Option<screen::Shot>, Outcome>);

/// A cue is only a timestamp. No audio crosses the webview boundary.
#[tauri::command]
pub fn game_cue(window: tauri::WebviewWindow, watch: State<'_, Watch>) {
    if window.label() == "main" && !privacy::paused() && !screen::paused() {
        watch.cue.notify_one();
    }
}

fn listen(app: &AppHandle, enabled: bool) {
    let _ = app.emit_to("main", "game-listening", enabled);
}

/// Keep the original 1.3 s sampling window, but wait between individual frames
/// in the cancellable future, not in a detached blocking capture loop.
async fn game_strip(cycle: Cycle, target: [u32; 2]) -> Result<Option<screen::Shot>, String> {
    let start = tokio::time::Instant::now();
    let mut frames = Vec::with_capacity(7);
    for i in 0..7 {
        tokio::time::sleep_until(start + Duration::from_millis(i * 1300 / 6)).await;
        let Some(frame) = cycle.capture(move || screen::game_frame(target)).await? else {
            return Ok(None);
        };
        frames.push(frame);
    }
    cycle.capture(move || screen::recent(&frames, true)).await
}

#[cfg(all(test, any(target_os = "macos", windows)))]
pub(crate) async fn game_strip_blocked() -> bool {
    matches!(game_strip(Cycle::now(), [0, 0]).await, Ok(None))
}

async fn follow_game(app: &AppHandle, prefs: WatchPrefs, target: [u32; 2], cycle: Cycle) {
    let watch = app.state::<Watch>();
    let mut frames = VecDeque::with_capacity(7);
    let mut last = Instant::now();
    let mut cue = None;
    let mut next = Instant::now() + Duration::from_secs(6);
    let mut ready = Instant::now();
    let mut listening = false;
    let mut tick = tokio::time::interval(Duration::from_millis(400));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    while cycle.current() {
        tokio::select! {
            biased;
            () = watch.changed.notified() => break,
            () = watch.cue.notified() => {
                if listening && frames.len() >= 5 && Instant::now() >= ready {
                    cue = Some(Instant::now());
                }
                continue;
            }
            _ = tick.tick() => {}
        }
        let now = Instant::now();
        if now < ready {
            continue;
        }
        if now.duration_since(last) > Duration::from_millis(900) {
            frames.clear();
            cue = None;
        }
        if let Err(reason) = crate::commands::background_vram(app).await {
            frames.clear();
            cue = None;
            if listening {
                listen(app, false);
                listening = false;
            }
            let buffered = (prefs.clone(), Err(Outcome::Deferred(reason)));
            if look(app, false, Some(buffered), cycle).await.is_none() {
                break;
            }
            ready = Instant::now() + Duration::from_secs(30);
            continue;
        }
        if !cycle.current() {
            break;
        }
        last = now;
        let frame = cycle.capture(move || screen::game_frame(target)).await;
        if !cycle.current() {
            break;
        }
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
                match cycle
                    .capture(move || screen::recent(&recent, include_still))
                    .await
                {
                    Ok(None) => continue,
                    result => result,
                }
            }
        };
        if listening {
            listen(app, false);
            listening = false;
        }
        frames.clear();
        cue = None;
        if !cycle.current()
            || !is_allowed(app, false).await
            || app.state::<Mutex<Shell>>().lock().await.watch() != &prefs
        {
            break;
        }
        let buffered = (prefs.clone(), supplied.map_err(Outcome::Failed));
        let Some(result) = look(app, false, Some(buffered), cycle).await else {
            break;
        };
        let rest = match result.outcome {
            Outcome::Said(_) => prefs.game_cooldown,
            Outcome::Failed(_) | Outcome::Deferred(_) => 30,
            _ => 3,
        };
        ready = Instant::now() + Duration::from_secs(u64::from(rest));
    }
    listen(app, false);
}

/// Runs as long as the app.
pub async fn run(app: AppHandle) {
    loop {
        let cycle = Cycle::now();
        if privacy::paused() {
            // Wait on the observed epoch, never on a worker that immediately
            // returns while paused. A resume before this await is not lost.
            privacy::changed(cycle.epoch).await;
            continue;
        }
        if interruptible(privacy::changed(cycle.epoch), automatic(&app, cycle))
            .await
            .is_none()
        {
            // Dropping follow_game discards its frame buffer and pending cue.
            listen(&app, false);
        }
    }
}

async fn automatic(app: &AppHandle, cycle: Cycle) {
    let watch = app.state::<Watch>();
    if screen::paused() {
        watch.changed.notified().await;
        return;
    }
    let (prefs, cooldown) = {
        let shell = app.state::<Mutex<Shell>>();
        let shell = shell.lock().await;
        (shell.watch().clone(), shell.watching())
    };
    let Some(cooldown) = cooldown else {
        watch.changed.notified().await;
        return;
    };
    if prefs.game
        && (prefs.lively || prefs.on_shout)
        && let Some(target) = prefs.target
    {
        follow_game(app, prefs, target, cycle).await;
        return;
    }
    let every = {
        let last = watch
            .last
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let outcome = last
            .as_ref()
            .filter(|look| look.epoch == cycle.epoch)
            .map(|look| &look.outcome);
        next_delay(prefs.game, cooldown, outcome)
    };
    tokio::select! {
        biased;
        () = watch.changed.notified() => return,
        () = tokio::time::sleep(every) => {}
    }
    let _ = look(app, false, None, cycle).await;
}

/// Re-evaluate the timer after a visibility, settings or privacy change.
pub fn refresh(app: &AppHandle) {
    let watch = app.state::<Watch>();
    watch.revision.fetch_add(1, Ordering::Release);
    watch.replace_review(None);
    let paused = privacy::paused() || screen::paused();
    if paused {
        listen(app, false);
        if let Ok(mut seen) = watch.seen.try_lock() {
            *seen = Seen::default();
        }
    }
    let mut last = watch
        .last
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let _ = last.take_if(|look| paused || look.epoch != privacy::epoch());
    drop(last);
    watch.changed.notify_one();
}

async fn look(
    app: &AppHandle,
    is_asked_for: bool,
    buffered: Option<Buffered>,
    cycle: Cycle,
) -> Option<Look> {
    let watch = app.state::<Watch>();
    let revision = watch.revision.load(Ordering::Acquire);
    let mut seen = watch.seen.lock().await;
    if !cycle.current() {
        return None;
    }
    if seen.cycle != cycle {
        *seen = Seen {
            cycle,
            ..Seen::default()
        };
    }
    let started = Instant::now();
    let at = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| time.as_millis() as u64);
    let mut debug = DebugLook {
        manual: is_asked_for,
        report: ScreenReport::quiet(Decision::Unfocused),
        ..Default::default()
    };
    let (picture, mut outcome) =
        glance(app, &mut seen, is_asked_for, buffered, &mut debug, cycle).await;
    let candidate = candidate_for(cycle, is_asked_for, &outcome, picture.as_deref()).await;
    // Finish all asynchronous checks before committing any part of a result.
    let shell = app.state::<Mutex<Shell>>();
    let shell = shell.lock().await;
    if !is_asked_for
        && (shell.watching().is_none()
            || shell.seeing_host() != seen.host
            || (matches!(outcome, Outcome::Said(_)) && candidate.is_none())
            || revision != watch.revision.load(Ordering::Acquire))
    {
        return None;
    }
    let avatar = shell.avatar();
    let publish = screen::finish_if_current(cycle.generation)?;
    if !cycle.current() {
        return None;
    }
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
    let offer = if let Some(candidate) = candidate {
        let owner = Owner::current(&seen.host).ok()?;
        let game = shell
            .watch()
            .game
            .then(|| match shell.watch().game_title.as_str() {
                title @ ("hsr" | "genshin" | "mc" | "apex" | "d2") => title.to_owned(),
                _ => String::new(),
            });
        // Re-read after inference: the previous bubble can be rated or undone
        // while the Client is waiting for an answer from the Server.
        debug.filtered = Rules::load(&shell.data_dir, owner, loki_core::now_ms())
            .ok()
            .and_then(|rules| rules.filtered(game.as_deref(), &candidate));
        Some((owner, game, candidate))
    } else {
        None
    };
    if let Outcome::Said(text) = &outcome {
        if debug.filtered.is_some() || !seen.recent.accept(text, is_asked_for, Instant::now()) {
            debug.report.decision = Decision::Duplicate;
            outcome = Outcome::Quiet;
        } else if !is_asked_for {
            seen.attention.reacted(Instant::now());
        }
    }
    if !is_asked_for
        && !matches!(outcome, Outcome::Deferred(_))
        && let Some(at) = debug.captured_at
    {
        seen.ratings.push_front(Rating {
            filtered: debug.filtered,
            at,
            score: debug.report.score,
            threshold: debug.report.threshold,
            decision: debug.report.decision,
        });
        seen.ratings.truncate(12);
    }
    debug.ratings.clone_from(&seen.ratings);
    let said = matches!(outcome, Outcome::Said(_));
    let look = Arc::new(Look {
        feedback_id: (said && offer.is_some()).then(|| Uuid::new_v4().to_string()),
        epoch: cycle.epoch,
        at,
        took_ms: started.elapsed().as_millis() as u64,
        picture,
        outcome,
        debug,
    });
    if said {
        let next = offer.map(|(owner, game, candidate)| Review {
            cycle,
            owner,
            game,
            candidate,
            look: look.clone(),
            deadline: Instant::now() + REVIEW_TIME,
        });
        if let Some(previous) = watch.replace_review(next)
            && Owner::current(shell.seeing_host()).ok() == Some(previous.owner)
        {
            previous.archive(app, shell.seeing_host());
        }
    }
    {
        let mut last = watch
            .last
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if !cycle.current() {
            // A pause may have cleared the old draft while we were computing
            // this one. Don't leave a new frame without a valid deadline.
            drop(last);
            watch.replace_review(None);
            return None;
        }
        *last = Some(look.clone());
    }
    if !cycle.current() {
        watch.replace_review(None);
        return None;
    }
    if let Err(error) = app.emit(LOOKED, look.as_ref()) {
        if said {
            watch.replace_review(None);
        }
        tracing::warn!(%error, "a remark was not heard");
    } else if let Some(id) = look.feedback_id.clone() {
        let handle = app.clone();
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(REVIEW_TIME).await;
            let _ = finish_review(&handle, &id, None, true).await;
        });
    }
    drop(shell);
    drop(publish);
    if !is_asked_for && matches!(look.outcome, Outcome::Said(_)) && avatar.pranks && avatar.shown {
        let mut last = watch
            .last_prank
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if last.is_none_or(|at| at.elapsed() >= Duration::from_secs(600)) && cycle.current() {
            *last = Some(Instant::now());
            let handle = app.clone();
            tauri::async_runtime::spawn(async move {
                if cycle.current()
                    && interruptible(privacy::changed(cycle.epoch), crate::prank::play(&handle))
                        .await
                        .is_none()
                {
                    crate::prank::dismiss(&handle);
                }
            });
        }
    }
    Some(look.as_ref().clone())
}

/// A look that waited its turn may come after the user said stop.
async fn is_allowed(app: &AppHandle, is_asked_for: bool) -> bool {
    !privacy::paused() && !screen::paused() && (is_asked_for || interval(app).await.is_some())
}

async fn ask_host(app: &AppHandle, errand: Errand, cycle: Cycle) -> Answer {
    let (send, answered) = oneshot::channel();
    let watch = app.state::<Watch>();
    *watch
        .errand
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Pending {
        id: errand.id.clone(),
        cycle,
        send,
    });
    let _waiting = Waiting {
        watch: &watch,
        id: &errand.id,
    };
    {
        let _permit = screen::finish_if_current(cycle.generation)
            .ok_or_else(|| Outcome::Failed(INTERRUPTED.into()))?;
        if !cycle.current() {
            return Err(Outcome::Failed(INTERRUPTED.into()));
        }
        app.emit_to("main", ERRAND, &errand)
            .map_err(|error| Outcome::Failed(format!("無法把截圖交給主視窗：{error}")))?;
    }
    match tokio::time::timeout(HOST_TIMEOUT, answered).await {
        Ok(Ok(answer)) => answer,
        _ => Err(Outcome::Failed("伺服器太久沒有回應".into())),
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
    cycle: Cycle,
) -> (Option<String>, Outcome) {
    if !is_allowed(app, is_asked_for).await || !cycle.current() {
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
            cycle,
            source: Some(prefs.clone()),
            host,
            ..Seen::default()
        };
    }
    let buffered = match buffered {
        Some((source, _)) if source != prefs => return (None, Outcome::Quiet),
        Some((_, Err(reason))) => return (None, reason),
        Some((_, Ok(picture))) => Some(picture),
        None => None,
    };
    if !is_asked_for && let Err(reason) = crate::commands::background_vram(app).await {
        return (None, Outcome::Deferred(reason));
    }
    if !cycle.current() || !is_allowed(app, is_asked_for).await {
        return (None, Outcome::Quiet);
    }
    let (spot, shade) = (avatar::spot(app), avatar::shade(app));
    if is_asked_for && prefs.game {
        return (None, Outcome::Failed("請切回已指定的遊戲視窗".into()));
    }
    let capture_start = Instant::now();
    let focus = if !is_asked_for && !prefs.game {
        cycle.foreground().await
    } else {
        None
    };
    if !cycle.current() {
        return (None, Outcome::Quiet);
    }
    let shot = if let Some(shot) = buffered {
        Ok(shot)
    } else if prefs.game {
        let Some(target) = prefs.target else {
            return (None, Outcome::Failed("請先選擇遊戲視窗".into()));
        };
        game_strip(cycle, target).await
    } else {
        let masks = if is_asked_for {
            Vec::new()
        } else {
            screen::own_windows(app, spot)
        };
        cycle
            .capture(move || screen::capture(spot, shade, &masks).map(Some))
            .await
    };
    let shot = match shot {
        Ok(Some(shot)) if cycle.current() => shot,
        Ok(_) => return (None, Outcome::Quiet),
        Err(problem) => return (None, Outcome::Failed(problem)),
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
    if !still_current(app, &prefs).await || !cycle.current() {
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
    if !is_asked_for {
        // Local vision uses just the first style. A host may choose any
        // of the allowed styles, so do not assume it chose the first one.
        if matches!(&viewer, Viewer::LocalVision) {
            debug.commentary.extend(commentary.first().copied());
        } else {
            debug.commentary.clone_from(&commentary);
        }
    }
    let started_waiting = Instant::now();
    if !cycle.current() {
        return (None, Outcome::Quiet);
    }
    let guide = if prefs.game && !is_asked_for && !matches!(&viewer, Viewer::Host { .. }) {
        app.state::<Mutex<Shell>>()
            .lock()
            .await
            .game_guide(&prefs.game_title)
            .await
    } else {
        None
    };
    if !cycle.current() {
        return (None, Outcome::Quiet);
    }
    let answer = match viewer {
        Viewer::LocalVision => {
            crate::vision::look(
                &shot,
                &prefs,
                is_asked_for,
                &seen.recent,
                &commentary,
                guide.as_ref(),
            )
            .await
        }
        Viewer::Here(onlooker) if is_asked_for => onlooker
            .describe_screen(&shot.jpeg)
            .await
            .map_err(|error| explain(&error)),
        Viewer::Here(onlooker) => {
            let glimpse = Glimpse {
                guide,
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
                epoch: cycle.epoch,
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
            match ask_host(app, errand, cycle).await {
                Ok(report) => Ok(report),
                Err(Outcome::Failed(problem)) => Err(problem),
                Err(outcome) => {
                    debug.request_ms = Some(started_waiting.elapsed().as_millis() as u64);
                    return (None, outcome);
                }
            }
        }
    };
    debug.request_ms = Some(started_waiting.elapsed().as_millis() as u64);
    // Even an obsolete reply may have a useful score. Never log its text.
    if let Ok(report) = &answer {
        debug.report.score = report.score;
        debug.report.threshold = report.threshold;
    }
    if !cycle.current()
        || !still_current(app, &prefs).await
        || (focus.is_some() && cycle.foreground().await != focus)
        || !cycle.current()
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
            tracing::warn!("no remark");
            return (Some(picture), Outcome::Failed(problem));
        }
    };
    // Only what the model has really seen counts as seen.
    seen.sketch = Some(shot.sketch);
    (Some(picture), outcome)
}

async fn candidate_for(
    cycle: Cycle,
    manual: bool,
    outcome: &Outcome,
    photo: Option<&str>,
) -> Option<Candidate> {
    let (false, Outcome::Said(text), Some(photo)) = (manual, outcome, photo) else {
        return None;
    };
    let text = text.clone();
    let photo = photo.to_owned();
    cycle
        .capture(move || {
            let jpeg = photo
                .strip_prefix("data:image/jpeg;base64,")
                .and_then(|data| STANDARD.decode(data).ok())
                .unwrap_or_default();
            Ok(Some(Candidate::new(&text, &jpeg)))
        })
        .await
        .ok()
        .flatten()
}

/// Stale clicks and old timers must never consume a newer bubble. Serialize
/// with the final publish check, but don't wait on the in-flight model's lock.
async fn finish_review(
    app: &AppHandle,
    id: &str,
    kind: Option<Kind>,
    timeout: bool,
) -> Result<(), String> {
    let cycle = Cycle::now();
    let shell = app.state::<Mutex<Shell>>();
    let shell = shell.lock().await;
    let watch = app.state::<Watch>();
    let _permit = screen::finish_if_current(cycle.generation).ok_or(STALE)?;
    if !cycle.current() || shell.watching().is_none() {
        return Err(STALE.into());
    }
    let review = watch
        .take_review(id, cycle, Instant::now(), timeout)
        .ok_or(STALE)?;
    let owner = Owner::current(shell.seeing_host())?;
    if !cycle.current() || owner != review.owner {
        return Err(STALE.into());
    }
    if kind != Some(Kind::Wrong) {
        review.archive(app, shell.seeing_host());
    } else {
        // Even if saving the preference fails, never retry this caption.
        watch
            .last
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take_if(|look| look.feedback_id.as_deref() == Some(id));
    }
    if let Some(kind) = kind {
        let now = loki_core::now_ms();
        let mut rules = Rules::load(&shell.data_dir, owner, now)?;
        rules.add(kind, review.game, &review.candidate, now)?;
        if !cycle.current() {
            return Err(STALE.into());
        }
        rules.save(&shell.data_dir)?;
        let _ = app.emit_to(
            "main",
            PREFERENCES_CHANGED,
            (kind == Kind::Wrong).then_some(id),
        );
    }
    Ok(())
}

#[tauri::command]
pub(crate) async fn rate_remark(
    window: tauri::WebviewWindow,
    id: String,
    kind: Option<Kind>,
) -> Result<(), String> {
    if window.label() != "avatar" {
        return Err("請從桌面角色的搭話氣泡回饋".into());
    }
    finish_review(window.app_handle(), &id, kind, false).await
}

#[tauri::command]
pub(crate) async fn remark_preferences(
    window: tauri::WebviewWindow,
    shell: State<'_, Mutex<Shell>>,
) -> Result<Vec<Preference>, String> {
    if window.label() != "main" {
        return Err("請從主視窗查看搭話偏好".into());
    }
    let shell = shell.lock().await;
    let owner = Owner::current(shell.seeing_host())?;
    Ok(Rules::load(&shell.data_dir, owner, loki_core::now_ms())?.list())
}

#[tauri::command]
pub(crate) async fn undo_remark_preference(
    window: tauri::WebviewWindow,
    shell: State<'_, Mutex<Shell>>,
    id: String,
) -> Result<(), String> {
    if window.label() != "main" {
        return Err("請從主視窗復原搭話偏好".into());
    }
    let shell = shell.lock().await;
    let owner = Owner::current(shell.seeing_host())?;
    let mut rules = Rules::load(&shell.data_dir, owner, loki_core::now_ms())?;
    rules.undo(&id)?;
    rules.save(&shell.data_dir)?;
    Ok(())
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
    let cycle = Cycle::now();
    if privacy::paused() {
        return Err(privacy::PAUSED.into());
    }
    if screen::paused() {
        return Err(screen::PAUSED.into());
    }
    screen::ask_permission();
    interruptible(privacy::changed(cycle.epoch), look(&app, true, None, cycle))
        .await
        .flatten()
        .filter(|_| cycle.current())
        .ok_or_else(|| INTERRUPTED.to_owned())
}

impl Watch {
    pub(crate) fn clear_archived_preview(&self) {
        self.replace_review(None);
        self.last
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take_if(|look| !look.debug.manual && matches!(look.outcome, Outcome::Said(_)));
    }
}

#[tauri::command]
pub fn last_look(watch: State<'_, Watch>) -> Option<Look> {
    let cycle = Cycle::now();
    watch
        .last
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .as_ref()
        .filter(|look| look.epoch == cycle.epoch && cycle.current())
        .map(|look| look.as_ref().clone())
}

/// What came of an errand. An answer to an earlier one counts for nothing.
#[tauri::command]
pub fn answer_look(
    watch: State<'_, Watch>,
    id: String,
    report: Option<ScreenReport>,
    problem: Option<String>,
    deferred: Option<bool>,
) {
    if let Some(pending) = watch.take_errand(&id)
        && pending.cycle.current()
    {
        let answer = match problem {
            Some(reason) if deferred == Some(true) => Err(Outcome::Deferred(reason)),
            Some(reason) => Err(Outcome::Failed(reason)),
            None => Ok(report.unwrap_or_default()),
        };
        let _ = pending.send.send(answer);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn offer(id: &str, deadline: Instant) -> Review {
        let cycle = Cycle::now();
        Review {
            cycle,
            owner: Owner::current("").unwrap(),
            game: None,
            candidate: Candidate::new("漂亮的一球", &[]),
            look: Arc::new(Look {
                feedback_id: Some(id.into()),
                epoch: cycle.epoch,
                at: 10,
                took_ms: 5,
                picture: Some("in-memory-only".into()),
                outcome: Outcome::Said("漂亮的一球".into()),
                debug: DebugLook::default(),
            }),
            deadline,
        }
    }

    #[test]
    fn replayed_decisions_and_stale_timers_cannot_claim_a_new_bubble() {
        let watch = Watch::default();
        let now = Instant::now();
        let deadline = now + REVIEW_TIME;
        let current = offer("new", deadline);
        let cycle = current.cycle;
        let old_epoch = Cycle {
            epoch: cycle.epoch.wrapping_sub(2),
            ..cycle
        };
        let old_generation = Cycle {
            generation: cycle.generation.wrapping_sub(1),
            ..cycle
        };
        watch.replace_review(Some(current));
        assert!(watch.take_review("old", cycle, now, false).is_none());
        assert!(watch.take_review("old", cycle, deadline, true).is_none());
        assert!(watch.take_review("new", old_epoch, now, false).is_none());
        assert!(
            watch
                .take_review("new", old_generation, now, false)
                .is_none()
        );
        assert!(watch.take_review("new", cycle, now, true).is_none());
        assert!(watch.take_review("new", cycle, deadline, false).is_none());
        assert!(watch.take_review("new", cycle, now, false).is_some());
        assert!(watch.take_review("new", cycle, now, false).is_none());
        assert!(watch.take_review("new", cycle, deadline, true).is_none());
    }

    #[test]
    fn deleting_a_preview_cancels_delayed_archival_and_releases_the_frame() {
        let watch = Watch::default();
        let deadline = Instant::now() + REVIEW_TIME;
        let current = offer("current", deadline);
        let cycle = current.cycle;
        let frame = Arc::downgrade(&current.look);
        *watch.last.lock().unwrap() = Some(current.look.clone());
        watch.replace_review(Some(current));
        watch.clear_archived_preview();
        assert!(frame.upgrade().is_none());
        assert!(
            watch
                .take_review("current", cycle, deadline, true)
                .is_none()
        );
        assert!(
            watch
                .take_review("current", cycle, Instant::now(), false)
                .is_none()
        );
    }

    #[tokio::test]
    async fn manual_quiet_and_cancelled_looks_never_enter_the_feedback_filter() {
        let said = Outcome::Said("好球！".into());
        let photo = Some("data:image/jpeg;base64,AQ==");
        let current = Cycle::now();
        let stale = Cycle {
            epoch: current.epoch.wrapping_sub(2),
            ..current
        };
        assert!(candidate_for(current, true, &said, photo).await.is_none());
        assert!(
            candidate_for(current, false, &Outcome::Quiet, photo)
                .await
                .is_none()
        );
        assert!(candidate_for(stale, false, &said, photo).await.is_none());
    }

    #[tokio::test]
    async fn old_frames_are_rejected_even_after_a_quick_pause_and_resume() {
        // Two toggles leave the same paused flag, but never the same epoch.
        let old = Cycle {
            epoch: privacy::epoch().wrapping_sub(2),
            ..Cycle::now()
        };
        let captured = old.capture::<()>(|| panic!("stale capture ran")).await;
        assert_eq!(captured, Ok(None));
    }

    #[tokio::test]
    async fn a_switch_wins_over_a_ready_result_and_a_fresh_job_can_run() {
        use std::future::{pending, ready};

        let published = std::cell::Cell::new(false);
        let result = interruptible(ready(()), async { published.set(true) }).await;
        assert_eq!(result, None);
        assert!(!published.get());
        assert_eq!(interruptible(pending(), ready(42)).await, Some(42));
    }

    #[tokio::test]
    async fn cancelling_a_remote_look_clears_only_its_own_waiter() {
        let watch = Watch::default();
        let switch = Notify::new();
        let waiting = async {
            let (send, answered) = oneshot::channel();
            *watch.errand.lock().unwrap() = Some(Pending {
                id: "current".into(),
                cycle: Cycle::now(),
                send,
            });
            let _waiting = Waiting {
                watch: &watch,
                id: "current",
            };
            assert!(watch.take_errand("late").is_none());
            switch.notify_one();
            answered.await
        };
        assert!(interruptible(switch.notified(), waiting).await.is_none());
        assert!(watch.errand.lock().unwrap().is_none());
    }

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
        let deferred = Outcome::Deferred("VRAM".into());
        assert_eq!(
            next_delay(true, delay, Some(&deferred)),
            Duration::from_secs(30)
        );
        assert_eq!(next_delay(false, delay, Some(&deferred)), delay);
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
