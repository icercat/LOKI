//! Read-only, device-local inbox. This module has no host, prompt, tool or
//! conversation handle. The only consumer is the main window's settings page.
mod wire;

use crate::{screen, watch};
use serde::Serialize;
use std::{
    collections::VecDeque,
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};
use tauri::{Manager, State, WebviewWindow};
use tokio::sync::{Mutex, RwLockWriteGuard, mpsc};
use wire::Update;

const LIMIT: usize = 80;
const TTL: Duration = Duration::from_secs(600);

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
enum Platform {
    Twitch,
    Youtube,
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct ViewerLine {
    platform: Platform,
    id: String,
    text: String,
}

#[derive(Serialize)]
struct Row {
    key: u64,
    platform: Platform,
    text: String,
}

#[derive(Serialize)]
pub struct Snapshot {
    enabled: bool,
    online: bool,
    rows: Vec<Row>,
}

#[derive(Default)]
struct Feed {
    online: bool,
    next: u64,
    rows: VecDeque<(Instant, u64, ViewerLine)>,
}

impl Feed {
    fn expire(&mut self, now: Instant) {
        while self
            .rows
            .front()
            .is_some_and(|(at, ..)| now.duration_since(*at) >= TTL)
        {
            self.rows.pop_front();
        }
    }

    fn apply(&mut self, update: Update, now: Instant) {
        self.expire(now);
        match update {
            Update::Online => self.online = true,
            Update::Clear => self.rows.clear(),
            Update::Delete(ids) => self.rows.retain(|(_, _, line)| !ids.contains(&line.id)),
            Update::Add(lines) if self.online => {
                for line in lines {
                    if self
                        .rows
                        .iter()
                        .any(|(_, _, old)| old.platform == line.platform && old.id == line.id)
                    {
                        continue;
                    }
                    if self.rows.len() == LIMIT {
                        self.rows.pop_front();
                    }
                    self.next += 1;
                    self.rows.push_back((now, self.next, line));
                }
            }
            Update::Add(_) => {}
        }
    }

    fn disconnect(&mut self) {
        self.online = false;
        self.rows.clear();
    }

    fn snapshot(&mut self, enabled: bool) -> Snapshot {
        self.expire(Instant::now());
        Snapshot {
            enabled,
            online: enabled && self.online,
            rows: self
                .rows
                .iter()
                .rev()
                .map(|(_, key, line)| Row {
                    key: *key,
                    platform: line.platform,
                    text: line.text.clone(),
                })
                .collect(),
        }
    }
}

async fn receive(feed: Arc<Mutex<Feed>>) {
    loop {
        let (send, mut events) = mpsc::channel(8);
        // Keep the connection inside the cancellable task. No detached reader
        // can write into a future session after a disable/re-enable.
        let connection = wire::listen(send);
        tokio::pin!(connection);
        let mut expiry = tokio::time::interval(Duration::from_secs(5));
        loop {
            tokio::select! {
                _ = &mut connection => break,
                Some(update) = events.recv() => feed.lock().await.apply(update, Instant::now()),
                _ = expiry.tick() => feed.lock().await.expire(Instant::now()),
            }
        }
        feed.lock().await.disconnect();
        tokio::time::sleep(Duration::from_secs(5)).await;
    }
}

#[derive(Default)]
struct Session {
    feed: Arc<Mutex<Feed>>,
    task: Option<tauri::async_runtime::JoinHandle<()>>,
    privacy: Option<RwLockWriteGuard<'static, ()>>,
}

impl Session {
    async fn protect_panel(&mut self, window: &WebviewWindow) {
        if self.privacy.is_none() {
            self.privacy = Some(screen::pause().await);
            watch::refresh(window.app_handle());
            #[cfg(windows)]
            let _ = window.set_content_protected(true);
        }
    }

    fn enable(&mut self, enabled: bool) {
        if enabled == self.task.is_some() {
            return;
        }
        if let Some(task) = self.task.take() {
            task.abort();
        }
        self.feed = Arc::default();
        if enabled {
            self.task = Some(tauri::async_runtime::spawn(receive(self.feed.clone())));
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        if let Some(task) = self.task.take() {
            task.abort();
        }
    }
}

pub struct Inbox {
    path: PathBuf,
    session: Mutex<Session>,
}

impl Inbox {
    pub fn new(folder: &Path) -> Self {
        let path = folder.join("audience.enabled");
        let mut session = Session::default();
        session.enable(fs::read(&path).is_ok_and(|s| s == b"1"));
        screen::protect_stream(session.task.is_some());
        Self {
            path,
            session: Mutex::new(session),
        }
    }

    // This one byte is the only persistent data.
    fn save(&self, enabled: bool) -> std::io::Result<()> {
        let folder = self.path.parent().expect("inbox preference has a parent");
        fs::create_dir_all(folder)?;
        let mut draft = tempfile::NamedTempFile::new_in(folder)?;
        draft.write_all(if enabled { b"1" } else { b"0" })?;
        draft.persist(&self.path)?;
        Ok(())
    }
}

fn main_only(window: &WebviewWindow) -> Result<(), String> {
    if window.label() != "main" {
        return Err("只限主視窗使用".into());
    }
    Ok(())
}

#[tauri::command]
pub async fn audience_set(
    window: WebviewWindow,
    inbox: State<'_, Inbox>,
    enabled: bool,
) -> Result<(), String> {
    main_only(&window)?;
    let mut session = inbox.session.lock().await;
    inbox.save(enabled).map_err(|_| "無法儲存聊天室開關")?;
    if enabled {
        session.protect_panel(&window).await;
    }
    screen::protect_stream(enabled);
    session.enable(enabled);
    Ok(())
}

#[tauri::command]
pub async fn audience_clear(window: WebviewWindow, inbox: State<'_, Inbox>) -> Result<(), String> {
    main_only(&window)?;
    let mut session = inbox.session.lock().await;
    if session.task.is_some() {
        // Discard queued additions as well. The new subscription skips history.
        session.enable(false);
        session.enable(true);
    }
    Ok(())
}

#[tauri::command]
pub async fn audience_read(
    window: WebviewWindow,
    inbox: State<'_, Inbox>,
) -> Result<Snapshot, String> {
    main_only(&window)?;
    let mut session = inbox.session.lock().await;
    let enabled = session.task.is_some();
    if enabled {
        session.protect_panel(&window).await;
    }
    let snapshot = session.feed.lock().await.snapshot(enabled);
    Ok(snapshot)
}

// Called only after React removes the text. Keep the exclusion through the
// compositor's last frame. Nothing changes the user's saved watch preferences.
#[tauri::command]
pub async fn audience_hide(window: WebviewWindow, inbox: State<'_, Inbox>) -> Result<(), String> {
    main_only(&window)?;
    let mut session = inbox.session.lock().await;
    if session.privacy.is_some() {
        tokio::time::sleep(Duration::from_millis(200)).await;
        #[cfg(windows)]
        let _ = window.set_content_protected(false);
        session.privacy = None;
        watch::refresh(window.app_handle());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(id: usize) -> ViewerLine {
        ViewerLine {
            platform: Platform::Twitch,
            id: format!("private-id-{id}"),
            text: format!("message {id}"),
        }
    }

    #[test]
    fn no_history_duplicates_or_external_ids_in_the_view() {
        let mut feed = Feed::default();
        let now = Instant::now();
        feed.apply(Update::Add(vec![line(0)]), now);
        feed.apply(Update::Online, now);
        let mut other = line(1);
        other.platform = Platform::Youtube;
        feed.apply(Update::Add(vec![line(1), line(1), other, line(2)]), now);
        let view = feed.snapshot(true);
        assert_eq!(view.rows.len(), 3);
        assert_eq!(view.rows[0].text, "message 2");
        assert!(!serde_json::to_string(&view).unwrap().contains("private-id"));
        feed.apply(Update::Delete(vec![line(1).id]), now);
        assert_eq!(feed.rows.len(), 1);
        feed.apply(Update::Clear, now);
        assert!(feed.rows.is_empty());
    }

    #[test]
    fn bounded_and_ephemeral_even_while_the_page_is_closed() {
        let mut feed = Feed::default();
        let now = Instant::now();
        feed.apply(Update::Online, now);
        feed.apply(Update::Add((0..=LIMIT).map(line).collect()), now);
        assert_eq!(feed.rows.len(), LIMIT);
        assert_eq!(feed.rows[0].2, line(1));
        feed.expire(now + TTL);
        assert!(feed.rows.is_empty());
        feed.apply(Update::Add(vec![line(0)]), now);
        feed.disconnect();
        assert!(!feed.online && feed.rows.is_empty());
    }

    #[test]
    fn only_the_switch_survives_restart() {
        let folder = tempfile::tempdir().unwrap();
        let inbox = Inbox::new(folder.path());
        assert!(inbox.session.try_lock().unwrap().task.is_none());
        inbox.save(true).unwrap();
        assert_eq!(fs::read(&inbox.path).unwrap(), b"1");
        inbox.save(false).unwrap();
        assert_eq!(fs::read(&inbox.path).unwrap(), b"0");
        assert_eq!(folder.path().read_dir().unwrap().count(), 1);
    }

    #[tokio::test]
    #[ignore = "requires a local OneComme instance"]
    async fn local_onecomme_connects_and_disabling_revokes_the_reader() {
        let mut session = Session::default();
        session.enable(true);
        let before = session.feed.clone();
        tokio::time::timeout(Duration::from_secs(7), async {
            while !before.lock().await.online {
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        })
        .await
        .unwrap();
        session.enable(false);
        assert!(!Arc::ptr_eq(&before, &session.feed));
        assert!(session.task.is_none());
        assert!(!session.feed.lock().await.online);
    }
}
