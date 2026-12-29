//! A short, renewable diagnostic session, owned by the initiating window.
//! No user messages, images or microphone input are used to warm models.
mod monitor;
mod plan;

use loki_helpers::MemorySample;
use plan::Plan;
use serde::{Deserialize, Serialize};
use std::{
    path::Path,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Duration,
};
use tokio::{sync::watch, task::JoinHandle, time::Instant};

const TIMEOUT: Duration = Duration::from_secs(60);

#[derive(Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
enum Op {
    Start,
    Poll,
    Stop,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Command {
    op: Op,
    id: String,
    #[serde(default)]
    local_hearing: bool,
    #[serde(default)]
    wake: bool,
    #[serde(default)]
    system_voice: bool,
    // None: no server vision. An empty string means the configured chat model.
    vision_model: Option<String>,
}

/// This is constructed by the native desktop, never supplied as a remote path.
#[derive(Clone, Copy)]
pub enum Location<'a> {
    Server,
    Desktop {
        embedded: bool,
        watch_enabled: bool,
        local_vision: bool,
        watch_model: &'a str,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
enum State {
    Queued,
    Loading,
    Ready,
    Failed,
    Skipped,
    Evicted,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
enum Source {
    Ollama,
    Process,
    Delta,
}

#[derive(Clone, Serialize)]
struct Row {
    role: String,
    name: String,
    state: State,
    detail: String,
    vram_mb: Option<u64>,
    source: Option<Source>,
}

impl Row {
    fn status(&mut self, state: State, detail: impl Into<String>) {
        self.state = state;
        self.detail = detail.into();
        if state != State::Ready {
            self.vram_mb = None;
            self.source = None;
        }
    }
    fn measured(&mut self, value: Option<(u64, Source)>) {
        (self.vram_mb, self.source) = value.unzip();
    }
}

#[derive(Default, Clone, Serialize)]
pub struct Snapshot {
    active: bool,
    vram: Option<MemorySample>,
    min_free_mb: Option<u32>,
    peak_used_mb: Option<u32>,
    models: Vec<Row>,
}

impl Snapshot {
    fn sample(&mut self, sample: Option<MemorySample>) {
        if let Some(now) = &sample {
            if self
                .vram
                .as_ref()
                .is_some_and(|last| last.card != now.card || last.total_mb != now.total_mb)
            {
                self.min_free_mb = None;
                self.peak_used_mb = None;
            }
            self.min_free_mb = Some(now.free_mb.min(self.min_free_mb.unwrap_or(u32::MAX)));
            self.peak_used_mb = Some(now.used_mb.max(self.peak_used_mb.unwrap_or(0)));
        }
        self.vram = sample;
    }
}

type Report = Arc<Mutex<Snapshot>>;
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(PoisonError::into_inner)
}

struct Session {
    id: String,
    report: Report,
    deadline: watch::Sender<Instant>,
    task: JoinHandle<()>,
}

impl Drop for Session {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn expired(mut deadline: watch::Receiver<Instant>) {
    loop {
        let until = *deadline.borrow_and_update();
        tokio::select! {
            biased;
            res = deadline.changed() => if res.is_err() { return; },
            _ = tokio::time::sleep_until(until) => return,
        }
    }
}

/// Shared between the local UI and the host's designated settings device.
/// The worker owns every pin. Cancelling or expiring the worker drops them all.
#[derive(Default)]
pub struct Controller(Mutex<Option<Session>>);

impl Controller {
    pub fn active(&self) -> bool {
        lock(&self.0)
            .as_ref()
            .is_some_and(|s| !s.task.is_finished())
    }

    pub fn cancel(&self) {
        lock(&self.0).take();
    }

    pub fn apply(
        &self,
        folder: &Path,
        view: Location<'_>,
        command: Command,
    ) -> Result<Snapshot, String> {
        if !(16..=64).contains(&command.id.len())
            || !command
                .id
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'-')
        {
            return Err("壓力測試識別碼無效".into());
        }
        let mut current = lock(&self.0);
        current.take_if(|s| s.task.is_finished() || *s.deadline.borrow() <= Instant::now());
        if let Some(session) = current.as_ref() {
            if session.id != command.id {
                return Err("此電腦已有另一個壓力測試進行中".into());
            }
            let mut snapshot = lock(&session.report).clone();
            if command.op == Op::Stop {
                current.take();
                snapshot.active = false;
            } else {
                session.deadline.send_replace(Instant::now() + TIMEOUT);
            }
            return Ok(snapshot);
        }
        if command.op != Op::Start {
            return Ok(Snapshot::default());
        }

        let Plan { rows, tasks } = Plan::load(folder, view, &command)?;
        let snapshot = Snapshot {
            active: true,
            models: rows,
            ..Snapshot::default()
        };
        let report = Arc::new(Mutex::new(snapshot.clone()));
        let results = report.clone();
        let (deadline, heartbeat) = watch::channel(Instant::now() + TIMEOUT);
        let task = tokio::spawn(async move {
            tokio::select! {
                biased;
                () = expired(heartbeat) => (),
                () = monitor::run(results,tasks) => (),
            }
        });
        *current = Some(Session {
            id: command.id,
            report,
            deadline,
            task,
        });
        Ok(snapshot)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn cmd(op: &str, id: &str) -> Command {
        serde_json::from_value(json!({"op":op,"id":id})).unwrap()
    }
    #[tokio::test]
    async fn only_the_initiator_can_renew_or_stop_a_session() {
        let dir = tempfile::tempdir().unwrap();
        let c = Controller::default();
        let send = |op, id| c.apply(dir.path(), Location::Server, cmd(op, id));
        let owner = "test-first-session";
        assert!(send("start", owner).unwrap().active);
        assert!(c.active());
        for op in ["start", "poll", "stop"] {
            assert!(send(op, "second-test-session").is_err());
        }
        assert!(send("poll", owner).unwrap().active);
        assert!(!send("stop", owner).unwrap().active);
        assert!(!c.active());
        assert!(!send("poll", owner).unwrap().active);
        assert!(!send("stop", owner).unwrap().active);
        assert!(send("start", "").is_err());
    }
    #[tokio::test]
    async fn dropping_the_heartbeat_wakes_the_watchdog() {
        let (tx, rx) = watch::channel(Instant::now() + TIMEOUT);
        drop(tx);
        tokio::time::timeout(Duration::from_millis(250), expired(rx))
            .await
            .unwrap();
        let (_tx, rx) = watch::channel(Instant::now());
        tokio::time::timeout(Duration::from_millis(250), expired(rx))
            .await
            .unwrap();
    }
    #[test]
    fn snapshots_track_real_free_and_peak_memory_not_model_sums() {
        let mut s = Snapshot::default();
        for (used_mb, free_mb) in [(100, 788), (550, 350), (340, 500)] {
            s.sample(Some(MemorySample {
                card: "GPU".into(),
                total_mb: 1000,
                used_mb,
                free_mb,
            }));
        }
        assert_eq!(s.min_free_mb, Some(350));
        assert_eq!(s.peak_used_mb, Some(550));
        assert_eq!(s.vram.as_ref().unwrap().free_mb, 500);
        s.sample(None);
        assert!(s.vram.is_none());
        assert_eq!(s.min_free_mb, Some(350));
    }

    #[tokio::test]
    #[ignore = "requires an isolated LOKI_HELPERS_DIR with the four installed helpers and a GPU"]
    async fn four_local_models_stay_loaded_together_until_stopped() {
        let root = std::env::var_os("LOKI_HELPERS_DIR").expect("use an isolated helper folder");
        assert!(std::path::Path::new(&root).join("stress-fixture").is_file());
        let dir = tempfile::tempdir().unwrap();
        for section in ["voice", "memory", "hearing"] {
            crate::HostConfig::replace_table(
                dir.path(),
                section,
                &toml::from_str("kind='built_in'").unwrap(),
            )
            .unwrap();
        }
        let controller = Controller::default();
        let run = |op| {
            controller.apply(
                dir.path(),
                Location::Desktop {
                    embedded: true,
                    watch_enabled: true,
                    local_vision: true,
                    watch_model: "",
                },
                cmd(op, "four-models-residency"),
            )
        };
        let first = run("start").unwrap();
        assert_eq!(first.models.len(), 4);
        let start = Instant::now();
        let mut ready = None;
        let final_state = loop {
            tokio::time::sleep(Duration::from_secs(2)).await;
            let state = run("poll").unwrap();
            let count = state
                .models
                .iter()
                .filter(|r| r.state == State::Ready)
                .count();
            println!(
                "Loaded {count}/4, free MiB {:?}",
                state.vram.as_ref().map(|v| v.free_mb)
            );
            for row in &state.models {
                assert!(
                    !matches!(row.state, State::Failed | State::Evicted | State::Skipped),
                    "{} {}",
                    row.name,
                    row.detail
                );
            }
            if count == 4 {
                if ready.get_or_insert_with(Instant::now).elapsed() >= Duration::from_secs(10) {
                    break state;
                }
            } else {
                ready = None;
            }
            assert!(start.elapsed() < Duration::from_secs(360));
        };
        for model in &final_state.models {
            println!("{} {:?} {:?} MiB", model.name, model.source, model.vram_mb);
        }
        assert!(final_state.vram.is_some() && final_state.min_free_mb.is_some());
        assert!(!run("stop").unwrap().active);
        tokio::time::sleep(Duration::from_secs(1)).await;
        for job in [
            loki_helpers::Job::Hearing,
            loki_helpers::Job::Memory,
            loki_helpers::Job::Voice,
            loki_helpers::Job::Vision,
        ] {
            assert!(!loki_helpers::running(job).unwrap().is_pinned());
        }
    }
}
