use loki_helpers::update::Channel;
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::Write,
    path::Path,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

pub(super) const QUIET: Duration = Duration::from_secs(5 * 60);
const NORMAL_INTERVAL: Duration = Duration::from_secs(6 * 60 * 60);
const DEVELOPMENT_INTERVAL: Duration = Duration::from_secs(10 * 60);
pub(super) const POSTPONE_MS: u64 = 60 * 60 * 1000;
const NOTICE: Duration = Duration::from_secs(60);
const STALE: Duration = Duration::from_secs(90);
const POLICY_FILE: &str = "update-preferences.json";

pub(super) fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(super) struct Policy {
    pub automatic: bool,
    pub channel: Channel,
    // Temporary during rapid development. When retiring this switch, still
    // accept the old key so deny_unknown_fields cannot discard user settings.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub rapid_checks: bool,
    #[serde(default)]
    pub snooze_until: Option<u64>,
}

impl Default for Policy {
    fn default() -> Self {
        Self {
            automatic: true,
            channel: Channel::Preview,
            rapid_checks: false,
            snooze_until: None,
        }
    }
}

impl Policy {
    pub fn check_interval(self) -> Duration {
        if self.rapid_checks {
            DEVELOPMENT_INTERVAL
        } else {
            NORMAL_INTERVAL
        }
    }

    pub fn load(dir: &Path) -> Self {
        let path = dir.join(POLICY_FILE);
        let disabled = Self {
            automatic: false,
            ..Self::default()
        };
        match path.symlink_metadata() {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Self::default(),
            Ok(m) if m.is_file() && m.len() <= 4096 => fs::read(&path)
                .ok()
                .and_then(|bytes| serde_json::from_slice::<Self>(&bytes).ok())
                .map(|policy| Self {
                    channel: Channel::Preview,
                    ..policy
                })
                .unwrap_or(disabled),
            _ => disabled,
        }
    }

    pub fn save(&self, dir: &Path) -> std::io::Result<()> {
        fs::create_dir_all(dir)?;
        let mut draft = tempfile::NamedTempFile::new_in(dir)?;
        draft.write_all(&serde_json::to_vec(self)?)?;
        draft.as_file().sync_all()?;
        draft.persist(dir.join(POLICY_FILE))?;
        Ok(())
    }
}

#[derive(Clone, Copy, Debug)]
struct Report {
    at: Instant,
    busy: bool,
}

/// Renderer heartbeats carry no text. A suspended or missing renderer cannot
/// certify that its microphone, local draft or voice queue is idle.
pub(super) struct Activity {
    reports: [Option<Report>; 2],
    last_use: Instant,
    countdown: Option<Instant>,
    last_tick: Option<Instant>,
}

impl Activity {
    pub fn new(now: Instant) -> Self {
        Self {
            reports: [None; 2],
            last_use: now,
            countdown: None,
            last_tick: None,
        }
    }

    pub fn record(&mut self, now: Instant, quick: bool, busy: bool, interacted: bool) {
        let slot = &mut self.reports[usize::from(quick)];
        if busy || interacted || slot.is_some_and(|r| r.busy) {
            self.last_use = now;
            self.countdown = None;
        }
        *slot = Some(Report { at: now, busy });
    }

    pub fn blocker(&self, now: Instant, has_quick: bool) -> Option<&'static str> {
        for report in self.reports.iter().take(if has_quick { 2 } else { 1 }) {
            let Some(report) = report else {
                return Some("等待視窗回報使用狀態。");
            };
            if now.saturating_duration_since(report.at) > STALE {
                return Some("視窗尚未回應，已延後更新。");
            }
            if report.busy {
                return Some("Loki Omni 正在使用中或有未儲存的內容。");
            }
        }
        if now.saturating_duration_since(self.last_use) < QUIET {
            return Some("等 Loki Omni 閒置 5 分鐘後再更新。");
        }
        None
    }

    pub fn reset(&mut self) {
        self.countdown = None;
        self.last_tick = None;
    }

    pub fn deadline(&self) -> Option<Instant> {
        self.countdown
    }

    /// Require a late reply from every existing renderer. A heartbeat from
    /// before the warning appeared cannot authorize an unattended restart.
    pub fn confirmed(&self, now: Instant, has_quick: bool) -> bool {
        self.countdown.is_some_and(|deadline| now >= deadline)
            && self.blocker(now, has_quick).is_none()
            && self
                .reports
                .iter()
                .take(if has_quick { 2 } else { 1 })
                .all(|report| {
                    report.is_some_and(|r| {
                        now.saturating_duration_since(r.at) <= Duration::from_secs(15)
                    })
                })
    }

    /// A countdown must be continuous. Sleep/resume, a busy window, OBS or
    /// a postponement all require a fresh full notice period.
    pub fn tick(&mut self, now: Instant, blocked: bool) -> bool {
        if blocked {
            self.reset();
            return false;
        }
        if self
            .last_tick
            .is_some_and(|t| now.saturating_duration_since(t) > Duration::from_secs(15))
        {
            self.reset();
        }
        self.last_tick = Some(now);
        now >= *self.countdown.get_or_insert(now + NOTICE)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn channel_and_postponement_survive_restart_and_bad_preferences_fail_closed() {
        let root = tempfile::tempdir().unwrap();
        assert_eq!(Policy::load(root.path()), Policy::default());
        let selected = Policy {
            automatic: false,
            channel: Channel::Preview,
            rapid_checks: true,
            snooze_until: Some(123456),
        };
        selected.save(root.path()).unwrap();
        assert_eq!(Policy::load(root.path()), selected);
        fs::write(
            root.path().join(POLICY_FILE),
            r#"{"automatic":true,"channel":"4.0"}"#,
        )
        .unwrap();
        let result = Policy::load(root.path());
        assert_eq!(result.channel, Channel::Preview);
        assert!(!result.automatic);
    }

    #[test]
    fn old_preferences_keep_opt_out_and_snooze_on_the_fixed_preview_channel() {
        let root = tempfile::tempdir().unwrap();
        let file = root.path().join(POLICY_FILE);
        fs::write(
            &file,
            r#"{"automatic":false,"channel":"stable","snooze_until":123}"#,
        )
        .unwrap();
        let mut policy = Policy::load(root.path());
        assert_eq!(policy.channel, Channel::Preview);
        assert_eq!(policy.snooze_until, Some(123));
        assert!(!policy.automatic);
        assert!(!policy.rapid_checks);
        assert_eq!(policy.check_interval(), Duration::from_secs(21_600));
        policy.rapid_checks = true;
        policy.save(root.path()).unwrap();
        assert_eq!(
            Policy::load(root.path()).check_interval(),
            Duration::from_secs(600)
        );
        policy.rapid_checks = false;
        policy.save(root.path()).unwrap();
        assert_eq!(Policy::load(root.path()), policy);
        assert!(!fs::read_to_string(file).unwrap().contains("rapid_checks"));
    }

    #[test]
    fn an_idle_quick_window_does_not_override_an_active_main_window() {
        let now = Instant::now();
        let mut activity = Activity::new(now);
        activity.record(now, false, true, false);
        activity.record(now, true, false, false);
        assert!(activity.blocker(now, true).is_some());
        activity.record(now, false, false, false);
        let later = now + QUIET;
        assert!(activity.blocker(later, false).is_some());
        activity.record(later, false, false, false);
        assert!(activity.blocker(later, true).is_some());
        activity.record(later, true, false, false);
        assert!(activity.blocker(later, true).is_none());
        assert!(!activity.tick(later, false));
        activity.record(later, true, false, true);
        assert!(activity.deadline().is_none());
        assert!(activity.blocker(later, true).is_some());
    }

    #[test]
    fn every_renderer_must_report_after_the_countdown_starts() {
        let start = Instant::now();
        let mut activity = Activity::new(start);
        let ready = start + QUIET;
        activity.record(ready, false, false, false);
        activity.record(ready, true, false, false);
        for i in 0..=12 {
            activity.tick(ready + Duration::from_secs(i * 5), false);
        }
        let now = ready + NOTICE;
        assert!(!activity.confirmed(now, false));
        activity.record(now, false, false, false);
        assert!(activity.confirmed(now, false));
        assert!(!activity.confirmed(now, true));
        activity.record(now, true, false, false);
        assert!(activity.confirmed(now, true));
        activity.record(now, false, true, false);
        assert!(!activity.confirmed(now, true));
    }

    #[test]
    fn blocked_or_suspended_countdowns_cannot_complete() {
        let start = Instant::now();
        let mut activity = Activity::new(start);
        for i in 0..12 {
            assert!(!activity.tick(start + Duration::from_secs(i * 5), false));
        }
        assert!(!activity.tick(start + NOTICE, true));
        assert!(activity.deadline().is_none());
        assert!(!activity.tick(start + NOTICE, false));
        let resumed = start + NOTICE * 5;
        assert!(!activity.tick(resumed, false));
        for i in 1..12 {
            assert!(!activity.tick(resumed + Duration::from_secs(i * 5), false));
        }
        assert!(activity.tick(resumed + NOTICE, false));
    }
}
