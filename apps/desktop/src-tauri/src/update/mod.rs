//! Updates are local to the installed Windows desktop, including its embedded
//! host. Neither a chat message nor any remote settings form can install code.
mod policy;
pub(crate) mod recovery;
mod windows;

use crate::{Shell, commands::SigningIn, helpers::Downloads, pet::Easel, watch::Watch};
use loki_helpers::update::{self, Channel, Package, Release};
use policy::{Activity, POSTPONE_MS, Policy, QUIET, now_ms};
use serde::Serialize;
use std::{
    path::PathBuf,
    sync::{Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};
use tauri::{AppHandle, Emitter, Manager, WebviewWindow};
use windows::Installer;

const EVENT: &str = "update-changed";
const UNSUPPORTED: &str = "僅支援已安裝的 Windows x64 桌面版。";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
enum Phase {
    Idle,
    Checking,
    Available,
    Downloading,
    Ready,
    Installing,
    Failed,
}

#[derive(Clone, Serialize, PartialEq, Eq)]
pub(super) struct Snapshot {
    current: &'static str,
    supported: bool,
    automatic: bool,
    rapid_checks: bool,
    channel: Channel,
    phase: Phase,
    available: Option<String>,
    last_checked: Option<u64>,
    reason: Option<String>,
    install_at: Option<u64>,
    snooze_until: Option<u64>,
    recovery: Option<recovery::Report>,
}

struct Updater {
    dir: PathBuf,
    supported: bool,
    only_avatar: bool,
    session: Mutex<Session>,
}

struct Session {
    policy: Policy,
    phase: Phase,
    generation: u64,
    checked: Option<Instant>,
    last_checked: Option<u64>,
    release: Option<Release>,
    staged: Option<Installer>,
    activity: Activity,
    reason: Option<String>,
    probed: bool,
    recovery: Option<recovery::Report>,
}

impl Session {
    fn new(policy: Policy) -> Self {
        Self {
            policy,
            phase: Phase::Idle,
            generation: 0,
            checked: None,
            last_checked: None,
            release: None,
            staged: None,
            activity: Activity::new(Instant::now()),
            probed: false,
            recovery: None,
            reason: None,
        }
    }

    fn set_policy(&mut self, policy: Policy) {
        let invalidate =
            self.policy.automatic != policy.automatic || self.policy.channel != policy.channel;
        if invalidate {
            // Discard any package from a previous channel. In-flight results
            // from that generation are never used, even after switching back.
            self.generation += 1;
            self.release = None;
            self.staged = None;
            self.checked = None;
            self.last_checked = None;
            self.phase = Phase::Idle;
        }
        if invalidate || self.policy.snooze_until != policy.snooze_until {
            self.activity.reset();
            self.reason = None;
        }
        self.policy = policy;
    }

    fn due(&self, now: Instant) -> bool {
        self.policy.automatic
            && matches!(self.phase, Phase::Idle | Phase::Failed | Phase::Available)
            && self.checked.is_none_or(|then| {
                now.saturating_duration_since(then) >= self.policy.check_interval()
            })
    }

    fn failed(&mut self, reason: String) {
        self.phase = Phase::Failed;
        self.checked = Some(Instant::now());
        self.reason = Some(reason);
        self.activity.reset();
        self.staged = None;
        self.release = None;
    }

    fn snoozed(&self) -> bool {
        self.policy
            .snooze_until
            .is_some_and(|until| until > now_ms())
    }
}

impl Updater {
    fn lock(&self) -> MutexGuard<'_, Session> {
        self.session.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn snapshot(&self, state: &Session) -> Snapshot {
        let now = now_ms();
        Snapshot {
            current: env!("CARGO_PKG_VERSION"),
            supported: self.supported,
            automatic: state.policy.automatic,
            rapid_checks: state.policy.rapid_checks,
            channel: state.policy.channel,
            phase: state.phase,
            available: state.release.as_ref().map(|r| r.version.clone()),
            last_checked: state.last_checked,
            reason: state.reason.clone(),
            install_at: state
                .activity
                .deadline()
                .map(|at| now + at.saturating_duration_since(Instant::now()).as_millis() as u64),
            snooze_until: state.policy.snooze_until.filter(|&until| until > now),
            recovery: state.recovery.clone(),
        }
    }

    fn publish(&self, app: &AppHandle, state: &Session) -> Snapshot {
        let snapshot = self.snapshot(state);
        let _ = app.emit_to("main", EVENT, &snapshot);
        // The desktop pet can be the only visible window. It only needs
        // the deadline, never the manifest or the downloaded file.
        let deadline = snapshot.install_at.filter(|_| state.phase == Phase::Ready);
        let _ = app.emit_to("avatar", "update-deadline", deadline);
        snapshot
    }

    fn configure(
        &self,
        app: &AppHandle,
        change: impl FnOnce(&mut Policy),
    ) -> Result<Snapshot, String> {
        if !self.supported {
            return Err(UNSUPPORTED.into());
        }
        let mut state = self.lock();
        if state.phase == Phase::Installing {
            return Err("更新已開始安裝".into());
        }
        let mut policy = state.policy;
        change(&mut policy);
        policy
            .save(&self.dir)
            .map_err(|e| format!("無法儲存更新設定：{e}"))?;
        state.set_policy(policy);
        Ok(self.publish(app, &state))
    }
}

fn main_only(window: &WebviewWindow) -> Result<&AppHandle, String> {
    if window.label() != "main" {
        return Err("請從 Loki 主視窗設定更新".into());
    }
    Ok(window.app_handle())
}

#[tauri::command]
pub(super) fn update_status(window: WebviewWindow) -> Result<Snapshot, String> {
    let updater = main_only(&window)?.state::<Updater>();
    Ok(updater.snapshot(&updater.lock()))
}

#[tauri::command]
pub(super) fn update_configure(
    window: WebviewWindow,
    automatic: bool,
    channel: Channel,
    rapid_checks: Option<bool>,
) -> Result<Snapshot, String> {
    let app = main_only(&window)?;
    app.state::<Updater>().configure(app, |policy| {
        policy.automatic = automatic;
        policy.channel = channel;
        if let Some(rapid) = rapid_checks {
            policy.rapid_checks = rapid;
        }
    })
}

#[tauri::command]
pub(super) fn update_check(window: WebviewWindow) -> Result<Snapshot, String> {
    check(main_only(&window)?, true)
}

#[tauri::command]
pub(super) fn update_prepare(window: WebviewWindow) -> Result<Snapshot, String> {
    prepare(main_only(&window)?, true)
}

#[tauri::command]
pub(super) fn update_postpone(window: WebviewWindow) -> Result<Snapshot, String> {
    if !matches!(window.label(), "main" | "avatar") {
        return Err("請從主視窗或桌面角色延後更新。".into());
    }
    let app = window.app_handle();
    app.state::<Updater>()
        .configure(app, |p| p.snooze_until = Some(now_ms() + POSTPONE_MS))
}

#[tauri::command]
pub(super) fn update_activity(window: WebviewWindow, busy: bool, interacted: bool) {
    let quick = match window.label() {
        "main" => false,
        crate::quick::LABEL => true,
        _ => return,
    };
    let updater = window.state::<Updater>();
    if !updater.supported {
        return;
    }
    let mut state = updater.lock();
    let counting = state.activity.deadline().is_some();
    if !quick && !state.probed {
        state.probed = true;
        recovery::check_startup(window.app_handle().clone());
    }
    state
        .activity
        .record(Instant::now(), quick, busy, interacted);
    if counting && state.activity.deadline().is_none() {
        state.reason = Some("偵測到新的活動，已暫停倒數。".into());
        updater.publish(window.app_handle(), &state);
    }
}

fn check(app: &AppHandle, manual: bool) -> Result<Snapshot, String> {
    let updater = app.state::<Updater>();
    if !updater.supported {
        return Err(UNSUPPORTED.into());
    }
    let mut state = updater.lock();
    if !matches!(state.phase, Phase::Idle | Phase::Available | Phase::Failed)
        || (!manual && !state.due(Instant::now()))
    {
        return Ok(updater.snapshot(&state));
    }
    state.phase = Phase::Checking;
    state.reason = None;
    state.release = None;
    let channel = state.policy.channel;
    let generation = state.generation;
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        let result = update::check(channel, Package::Desktop).await;
        let updater = handle.state::<Updater>();
        let mut state = updater.lock();
        if generation != state.generation {
            return;
        }
        state.checked = Some(Instant::now());
        match result {
            Ok(release) => {
                state.last_checked = Some(now_ms());
                state.phase = if release.is_some() {
                    Phase::Available
                } else {
                    Phase::Idle
                };
                state.release = release;
            }
            Err(problem) => state.failed(problem),
        }
        updater.publish(&handle, &state);
    });
    Ok(updater.publish(app, &state))
}

fn prepare(app: &AppHandle, manual: bool) -> Result<Snapshot, String> {
    let updater = app.state::<Updater>();
    if !updater.supported {
        return Err(UNSUPPORTED.into());
    }
    let mut state = updater.lock();
    if state.phase != Phase::Available || (!manual && (!state.policy.automatic || state.snoozed()))
    {
        return Err("請先檢查可用的更新".into());
    }
    let release = state.release.clone().ok_or("沒有可安裝的版本")?;
    let generation = state.generation;
    let handle = app.clone();
    state.phase = Phase::Downloading;
    state.reason = None;
    tauri::async_runtime::spawn(async move {
        let result = match update::download(&release).await {
            Ok(bytes) => tokio::task::spawn_blocking(move || Installer::stage(&release, bytes))
                .await
                .unwrap_or_else(|_| Err("更新檔驗證中斷".into())),
            Err(error) => Err(error),
        };
        let updater = handle.state::<Updater>();
        let mut state = updater.lock();
        if generation != state.generation {
            return;
        }
        match result {
            Ok(staged) => {
                state.staged = Some(staged);
                state.phase = Phase::Ready;
                state.activity.reset();
            }
            Err(problem) => state.failed(problem),
        }
        updater.publish(&handle, &state);
    });
    Ok(updater.publish(app, &state))
}

fn busy(app: &AppHandle, state: &Session) -> Option<&'static str> {
    if state.snoozed() {
        return Some("已暫停自動安裝。");
    }
    let quick = app.get_webview_window(crate::quick::LABEL).is_some();
    if let Some(why) = state.activity.blocker(Instant::now(), quick) {
        return Some(why);
    }
    if !app.state::<Downloads>().update_idle()
        || !app.state::<Easel>().update_idle()
        || !app.state::<SigningIn>().update_idle()
        || !app.state::<Watch>().update_idle()
    {
        return Some("等待本機工作完成。");
    }
    if !app
        .state::<tokio::sync::Mutex<Shell>>()
        .try_lock()
        .is_ok_and(|s| s.update_idle(QUIET))
    {
        return Some("主機仍在處理工作，等待對話與工具閒置。");
    }
    None
}

async fn tick(app: &AppHandle) {
    let updater = app.state::<Updater>();
    let generation = {
        let mut state = updater.lock();
        if state.due(Instant::now()) {
            drop(state);
            let _ = check(app, false);
            return;
        }
        if state.phase != Phase::Ready
            && !(state.phase == Phase::Available && state.policy.automatic)
        {
            return;
        }
        if let Some(why) = busy(app, &state) {
            pause(app, &updater, &mut state, why);
            return;
        }
        state.generation
    };
    let gate = tokio::task::spawn_blocking(windows::pause_reason)
        .await
        .unwrap_or(Some("無法確認 Windows 閒置狀態，已延後更新。"));
    let mut state = updater.lock();
    if generation != state.generation || !matches!(state.phase, Phase::Available | Phase::Ready) {
        return;
    }
    if let Some(why) = busy(app, &state).or(gate) {
        pause(app, &updater, &mut state, why);
        return;
    }
    if state.phase == Phase::Available {
        drop(state);
        let _ = prepare(app, false);
        return;
    }
    let previous = state.activity.deadline();
    state.reason = None;
    if !state.activity.tick(Instant::now(), false) {
        if previous != state.activity.deadline() {
            updater.publish(app, &state);
        }
        // Hidden WebView2 timers can be throttled. Actively request an
        // up-to-date report during the final part of the countdown.
        if state
            .activity
            .deadline()
            .is_some_and(|d| d.saturating_duration_since(Instant::now()) <= Duration::from_secs(20))
        {
            let _ = app.emit_to("main", "update-ping", ());
            let _ = app.emit_to(crate::quick::LABEL, "update-ping", ());
        }
        return;
    }
    if !state.activity.confirmed(
        Instant::now(),
        app.get_webview_window(crate::quick::LABEL).is_some(),
    ) {
        pause(
            app,
            &updater,
            &mut state,
            "等待視窗再次確認沒有進行中的工作。",
        );
        return;
    }
    if !windows::installed() || state.staged.is_none() {
        state.failed("安裝位置或版本已改變，請重新開啟 Loki。".into());
        updater.publish(app, &state);
        return;
    }
    // Final operation before committing to exit. An incoming remote turn
    // must either acquire its busy guard first or be asked to reconnect.
    if !app
        .state::<tokio::sync::Mutex<Shell>>()
        .try_lock()
        .is_ok_and(|s| s.reserve_update(QUIET))
    {
        pause(
            app,
            &updater,
            &mut state,
            "主機剛收到新的工作，已暫停倒數。",
        );
        return;
    }
    state.phase = Phase::Installing;
    updater.publish(app, &state);
    drop(state);
    app.exit(0);
}

fn pause(app: &AppHandle, updater: &Updater, state: &mut Session, why: &str) {
    let changed = state.activity.deadline().is_some() || state.reason.as_deref() != Some(why);
    state.activity.reset();
    state.reason = Some(why.into());
    if changed {
        updater.publish(app, state);
    }
}

pub(super) fn start(app: &AppHandle, only_avatar: bool, dir: PathBuf) {
    let policy = Policy::load(&dir);
    let supported = windows::installed();
    app.manage(Updater {
        dir,
        supported,
        only_avatar,
        session: Mutex::new(Session {
            recovery: supported.then(recovery::read).flatten(),
            ..Session::new(policy)
        }),
    });
    if supported {
        let handle = app.clone();
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(Duration::from_secs(30)).await;
            loop {
                tick(&handle).await;
                tokio::time::sleep(Duration::from_secs(5)).await;
            }
        });
    }
}

pub(super) fn on_exit(app: &AppHandle) {
    let Some(updater) = app.try_state::<Updater>() else {
        return;
    };
    let (phase, installer) = {
        let mut state = updater.lock();
        (state.phase, state.staged.take())
    };
    // Drop any pending staging directory on an ordinary quit. Only a
    // completed idle countdown may request the installer handoff.
    if phase == Phase::Installing
        && let Some(installer) = installer
        && let Err(problem) = installer.launch(updater.only_avatar)
    {
        tracing::error!(%problem,"could not start the update installer");
        rfd::MessageDialog::new()
            .set_title("Loki 更新")
            .set_description("無法啟動安裝程式。請重新開啟 Loki，再到設定檢查更新。")
            .show();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_local_interval_applies_to_the_last_check_and_never_overrides_opt_out() {
        let last = Instant::now();
        let mut s = Session::new(Policy::default());
        assert!(s.due(last));
        s.checked = Some(last);
        assert!(!s.due(last + Duration::from_secs(21_599)));
        assert!(s.due(last + Duration::from_secs(21_600)));
        s.set_policy(Policy {
            rapid_checks: true,
            ..s.policy
        });
        assert!(!s.due(last + Duration::from_secs(599)));
        assert!(s.due(last + Duration::from_secs(600)));
        s.set_policy(Policy {
            rapid_checks: false,
            ..s.policy
        });
        assert!(!s.due(last + Duration::from_secs(601)));
        s.set_policy(Policy {
            automatic: false,
            rapid_checks: true,
            ..s.policy
        });
        assert!(!s.due(last + Duration::from_secs(86_400)));
    }

    #[test]
    fn rapid_checks_respect_failures_and_do_not_restart_an_update_in_progress() {
        let mut s = Session::new(Policy {
            channel: Channel::Preview,
            ..Policy::default()
        });
        s.failed("offline".into());
        let last = s.checked.unwrap();
        s.set_policy(Policy {
            rapid_checks: true,
            ..s.policy
        });
        assert_eq!(s.reason.as_deref(), Some("offline"));
        assert!(!s.due(last + Duration::from_secs(599)));
        assert!(s.due(last + Duration::from_secs(600)));
        for phase in [
            Phase::Checking,
            Phase::Downloading,
            Phase::Ready,
            Phase::Installing,
        ] {
            s.phase = phase;
            s.set_policy(Policy {
                rapid_checks: !s.policy.rapid_checks,
                ..s.policy
            });
            assert_eq!(s.generation, 0);
            assert_eq!(s.phase, phase);
            assert!(!s.due(last + Duration::from_secs(86_400)));
        }
    }

    #[test]
    fn disabling_or_switching_channels_invalidates_pending_work() {
        let mut s = Session::new(Policy::default());
        s.phase = Phase::Ready;
        assert!(!s.due(Instant::now()));
        s.set_policy(Policy {
            channel: Channel::Preview,
            ..s.policy
        });
        assert_eq!(s.generation, 1);
        assert_eq!(s.phase, Phase::Idle);
        assert!(s.due(Instant::now()));
        s.set_policy(Policy {
            automatic: false,
            ..s.policy
        });
        assert!(!s.due(Instant::now() + s.policy.check_interval()));
        assert_eq!(s.generation, 2);
    }

    #[test]
    fn failure_backs_off_and_postpone_resets_a_countdown() {
        let mut s = Session::new(Policy::default());
        s.failed("offline".into());
        assert!(!s.due(Instant::now()));
        assert!(s.due(Instant::now() + s.policy.check_interval()));
        s.phase = Phase::Ready;
        s.activity.tick(Instant::now(), false);
        s.set_policy(Policy {
            snooze_until: Some(now_ms() + POSTPONE_MS),
            ..s.policy
        });
        assert!(s.snoozed());
        assert!(s.activity.deadline().is_none());
    }
}
