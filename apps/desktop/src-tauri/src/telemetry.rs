//! Anonymous usage statistics, for those who agree to them.
//!
//! Nothing is counted, written or sent before somebody agrees, nor in a build
//! without a receiver. The file is the agreement: turning it off deletes it,
//! and with it the random id and all that was counted.

mod report;

use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::{Mutex as Lock, MutexGuard, PoisonError},
    time::Duration,
};

use loki_helpers::HelperError;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager, State};
use uuid::Uuid;

use report::{About, Outcome, Report};
pub use report::{Event, Feature};

/// Set when a release is built. Without it there is nobody to send to.
const RECEIVER: Option<&str> = option_env!("LOKI_TELEMETRY_URL");
const FILE: &str = "usage.json";
const TIMEOUT: Duration = Duration::from_secs(10);
/// Leaves the start of the app alone.
const FIRST_LOOK: Duration = Duration::from_secs(60);
const LOOK_EVERY: Duration = Duration::from_secs(30 * 60);
/// A report that arrives nowhere is not worth keeping.
const MOST_TRIES: u32 = 3;

/// What is on the disk while somebody agrees.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Kept {
    today: Report,
    /// A day that is over and was not sent yet.
    waiting: Option<Report>,
    tries: u32,
}

impl Kept {
    /// Closes the day that was, once another one has begun.
    fn on(self, day: &str) -> Self {
        if self.today.day == day {
            return self;
        }
        Self {
            today: Report::new(self.today.id, day, self.today.about.clone()),
            waiting: Some(self.today),
            tries: 0,
        }
    }
}

struct Held {
    kept: Option<Kept>,
    /// What the id will be, so that the preview shows the real one.
    next_id: Uuid,
}

#[derive(Debug, Default, Serialize)]
pub struct Status {
    /// Whether this build can send anything at all.
    offered: bool,
    enabled: bool,
    /// Exactly what would be sent if the day ended now.
    preview: String,
}

pub struct Usage {
    data_dir: PathBuf,
    receiver: Option<String>,
    client: Option<reqwest::Client>,
    held: Lock<Held>,
}

fn client(https_only: bool) -> Option<reqwest::Client> {
    reqwest::Client::builder()
        .https_only(https_only)
        .redirect(reqwest::redirect::Policy::none())
        .timeout(TIMEOUT)
        .build()
        .inspect_err(|error| tracing::warn!(%error, "no usage statistics can be sent"))
        .ok()
}

fn read(data_dir: &Path) -> Option<Kept> {
    let text = fs::read_to_string(data_dir.join(FILE)).ok()?;
    serde_json::from_str(&text)
        .inspect_err(|error| tracing::warn!(%error, "ignored {FILE}"))
        .ok()
}

fn today() -> String {
    time::OffsetDateTime::now_utc().date().to_string()
}

impl Usage {
    pub fn new(data_dir: PathBuf) -> Self {
        let receiver = RECEIVER.filter(|url| url.starts_with("https://"));
        Self::with(data_dir, receiver.map(str::to_owned), true)
    }

    fn with(data_dir: PathBuf, receiver: Option<String>, https_only: bool) -> Self {
        let held = Held {
            kept: receiver.as_ref().and_then(|_| read(&data_dir)),
            next_id: Uuid::new_v4(),
        };
        Self {
            client: receiver.as_ref().and_then(|_| client(https_only)),
            data_dir,
            receiver,
            held: Lock::new(held),
        }
    }

    fn held(&self) -> MutexGuard<'_, Held> {
        self.held.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn write(&self, kept: &Kept) -> io::Result<()> {
        fs::create_dir_all(&self.data_dir)?;
        let draft = self.data_dir.join(format!("{FILE}.new"));
        fs::write(&draft, serde_json::to_vec_pretty(kept)?)?;
        fs::rename(draft, self.data_dir.join(FILE))
    }

    /// Changes what is kept. Without consent there is nothing to change.
    fn change(&self, change: impl FnOnce(Kept) -> Kept) {
        let mut held = self.held();
        let Some(kept) = held.kept.take() else {
            return;
        };
        let next = change(kept);
        if let Err(error) = self.write(&next) {
            tracing::warn!(%error, "usage statistics were not kept");
        }
        held.kept = Some(next);
    }

    fn note(&self, event: Event, day: &str) {
        self.change(|kept| {
            let mut next = kept.on(day);
            next.today.counts.add(event);
            next
        });
    }

    fn status(&self, about: About, day: &str) -> Status {
        if self.receiver.is_none() {
            return Status::default();
        }
        let held = self.held();
        let report = match held.kept.clone() {
            Some(kept) => Report {
                about,
                ..kept.on(day).today
            },
            None => Report::new(held.next_id, day, about),
        };
        Status {
            offered: true,
            enabled: held.kept.is_some(),
            preview: report.text().unwrap_or_default(),
        }
    }

    fn agree(&self, about: About, day: &str) -> io::Result<()> {
        let mut held = self.held();
        if self.receiver.is_none() || held.kept.is_some() {
            return Ok(());
        }
        let kept = Kept {
            today: Report::new(held.next_id, day, about),
            waiting: None,
            tries: 0,
        };
        self.write(&kept)?;
        held.kept = Some(kept);
        Ok(())
    }

    /// Forgets everything. The next time starts with another id.
    fn withdraw(&self) -> io::Result<()> {
        let mut held = self.held();
        held.kept = None;
        held.next_id = Uuid::new_v4();
        for name in [FILE.to_owned(), format!("{FILE}.new")] {
            match fs::remove_file(self.data_dir.join(name)) {
                Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
                _ => {}
            }
        }
        Ok(())
    }

    async fn send(&self, report: &Report) -> Result<(), String> {
        let (Some(client), Some(receiver)) = (&self.client, &self.receiver) else {
            return Err("there is no receiver".into());
        };
        let text = report.text().map_err(|error| error.to_string())?;
        let request = client
            .post(receiver)
            .header("content-type", "application/json")
            .body(text);
        let answer = request.send().await.map_err(|error| error.to_string())?;
        if !answer.status().is_success() {
            return Err(answer.status().to_string());
        }
        Ok(())
    }

    /// Closes a day that is over and sends it. Today is never sent.
    async fn settle(&self, about: About, day: &str) {
        self.change(|kept| {
            // The day before keeps the version it was counted with.
            let mut next = kept.on(day);
            next.today.about = about;
            next
        });
        let waiting = self.held().kept.as_ref().and_then(|it| it.waiting.clone());
        let Some(report) = waiting else {
            return;
        };
        let sent = self.send(&report).await;
        if let Err(problem) = &sent {
            tracing::info!(%problem, "usage statistics were not sent");
        }
        self.change(|kept| {
            // Something else may be waiting by now, or nobody agrees any more.
            if kept.waiting.as_ref() != Some(&report) {
                return kept;
            }
            let tries = kept.tries + 1;
            let is_over = sent.is_ok() || tries >= MOST_TRIES;
            Kept {
                waiting: kept.waiting.filter(|_| !is_over),
                tries: if is_over { 0 } else { tries },
                ..kept
            }
        });
    }
}

/// Counts something, if the user agreed to it.
pub fn note(app: &AppHandle, event: Event) {
    if let Some(usage) = app.try_state::<Usage>() {
        usage.note(event, &today());
    }
}

/// How the download of a helper ended.
pub fn note_install(app: &AppHandle, problem: Option<&HelperError>) {
    let outcome = problem.map_or(Outcome::Ok, Outcome::from);
    note(app, Event::Install { outcome });
}

/// Runs as long as the app. Whatever goes wrong here stays here.
pub async fn run(app: AppHandle) {
    let usage = app.state::<Usage>();
    if usage.receiver.is_none() {
        return;
    }
    tokio::time::sleep(FIRST_LOOK).await;
    loop {
        let data_dir = usage.data_dir.clone();
        // Asking the graphics card for its name can take a moment.
        let about = tauri::async_runtime::spawn_blocking(move || About::here(&data_dir)).await;
        if let Ok(about) = about {
            usage.settle(about, &today()).await;
        }
        tokio::time::sleep(LOOK_EVERY).await;
    }
}

#[tauri::command(async)]
pub fn telemetry_status(usage: State<'_, Usage>) -> Status {
    usage.status(About::here(&usage.data_dir), &today())
}

#[tauri::command(async)]
pub fn telemetry_set(usage: State<'_, Usage>, enabled: bool) -> Result<Status, String> {
    let about = About::here(&usage.data_dir);
    if enabled {
        let agreed = usage.agree(about.clone(), &today());
        agreed.map_err(|error| format!("無法儲存設定：{error}"))?;
    } else {
        let withdrawn = usage.withdraw();
        withdrawn.map_err(|error| format!("無法刪除統計：{error}"))?;
    }
    Ok(usage.status(about, &today()))
}

#[tauri::command(async)]
pub fn telemetry_note(usage: State<'_, Usage>, event: Event) {
    usage.note(event, &today());
}

#[cfg(test)]
mod tests {
    use wiremock::{Mock, MockServer, ResponseTemplate, matchers::method};

    use super::*;

    const MONDAY: &str = "2026-12-21";
    const TUESDAY: &str = "2026-12-22";
    const CHAT: Event = Event::Used {
        feature: Feature::Chat,
    };

    async fn receiver(status: u16) -> MockServer {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(status))
            .mount(&server)
            .await;
        server
    }

    fn usage(folder: &tempfile::TempDir, server: &MockServer) -> Usage {
        Usage::with(folder.path().into(), Some(server.uri()), false)
    }

    /// Reading the host's settings writes them down first where there are none,
    /// so that happens in a folder of its own.
    fn about() -> About {
        About::here(tempfile::tempdir().unwrap().path())
    }

    async fn arrived(server: &MockServer) -> Vec<String> {
        let requests = server.received_requests().await.unwrap();
        let text = |request: &wiremock::Request| String::from_utf8(request.body.clone()).unwrap();
        requests.iter().map(text).collect()
    }

    #[tokio::test]
    async fn without_consent_nothing_is_written_or_sent() {
        let (folder, server) = (tempfile::tempdir().unwrap(), receiver(204).await);
        let usage = usage(&folder, &server);
        usage.note(CHAT, MONDAY);
        let status = usage.status(about(), MONDAY);
        assert!(status.offered && !status.enabled);
        assert!(!status.preview.contains("chat"));
        usage.settle(about(), TUESDAY).await;
        assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 0);
        assert!(arrived(&server).await.is_empty());
    }

    #[tokio::test]
    async fn without_a_receiver_nobody_can_agree() {
        let folder = tempfile::tempdir().unwrap();
        let usage = Usage::with(folder.path().into(), None, true);
        usage.agree(about(), MONDAY).unwrap();
        usage.note(CHAT, MONDAY);
        let status = usage.status(about(), MONDAY);
        assert!(!status.offered && !status.enabled && status.preview.is_empty());
        assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 0);
    }

    #[tokio::test]
    async fn the_preview_is_what_is_sent_and_once_a_day() {
        let (folder, server) = (tempfile::tempdir().unwrap(), receiver(204).await);
        let usage = usage(&folder, &server);
        let before = usage.status(about(), MONDAY).preview;
        usage.agree(about(), MONDAY).unwrap();
        assert_eq!(usage.status(about(), MONDAY).preview, before);
        usage.note(CHAT, MONDAY);
        usage.note(Event::FirstToken { ms: 700 }, MONDAY);
        let preview = usage.status(about(), MONDAY).preview;
        assert!(preview.contains("\"chat\": 1") && preview.contains("\"under_1s\": 1"));
        usage.settle(about(), MONDAY).await;
        assert!(arrived(&server).await.is_empty());
        // The app was started again in between.
        let usage = self::usage(&folder, &server);
        usage.settle(about(), TUESDAY).await;
        usage.settle(about(), TUESDAY).await;
        assert_eq!(arrived(&server).await, [preview]);
    }

    #[tokio::test]
    async fn a_day_keeps_the_version_it_was_counted_with() {
        let (folder, server) = (tempfile::tempdir().unwrap(), receiver(204).await);
        let usage = usage(&folder, &server);
        let old = About {
            version: "0.0.1".into(),
            ..about()
        };
        usage.agree(old, MONDAY).unwrap();
        usage.settle(about(), TUESDAY).await;
        assert!(arrived(&server).await[0].contains("\"0.0.1\""));
        let now = usage.status(about(), TUESDAY).preview;
        assert!(!now.contains("\"0.0.1\""));
    }

    #[tokio::test]
    async fn a_report_that_does_not_arrive_is_dropped() {
        let (folder, server) = (tempfile::tempdir().unwrap(), receiver(500).await);
        let usage = usage(&folder, &server);
        usage.agree(about(), MONDAY).unwrap();
        for _ in 0..5 {
            usage.settle(about(), TUESDAY).await;
        }
        assert_eq!(arrived(&server).await.len(), MOST_TRIES as usize);
        assert!(read(folder.path()).unwrap().waiting.is_none());
    }

    #[tokio::test]
    async fn turning_it_off_deletes_the_id_and_the_counts() {
        let (folder, server) = (tempfile::tempdir().unwrap(), receiver(204).await);
        let usage = usage(&folder, &server);
        usage.agree(about(), MONDAY).unwrap();
        usage.note(CHAT, MONDAY);
        let id = read(folder.path()).unwrap().today.id;
        usage.withdraw().unwrap();
        usage.settle(about(), TUESDAY).await;
        assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 0);
        assert!(arrived(&server).await.is_empty());
        usage.agree(about(), TUESDAY).unwrap();
        let again = read(folder.path()).unwrap().today;
        assert!(again.id != id && again.counts == Default::default());
    }

    #[tokio::test]
    async fn nothing_goes_out_unencrypted() {
        let (folder, server) = (tempfile::tempdir().unwrap(), receiver(204).await);
        let usage = Usage::with(folder.path().into(), Some(server.uri()), true);
        usage.agree(about(), MONDAY).unwrap();
        usage.settle(about(), TUESDAY).await;
        assert!(arrived(&server).await.is_empty());
    }
}
