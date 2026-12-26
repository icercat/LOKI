//! A private Client attachment store. Only a pending caption crosses the socket.
//! Pictures survive restarts and are never pruned by time, count or a new capture.
use std::path::PathBuf;

use base64::{Engine, engine::general_purpose::STANDARD};
use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;
use tauri::State;
use uuid::Uuid;

const JPEG: &str = "data:image/jpeg;base64,";

pub struct Archive(pub PathBuf);

#[derive(Debug, PartialEq, Serialize)]
pub struct Attachment {
    jpeg: String,
    score: Option<u32>,
    threshold: Option<u32>,
}

#[derive(Serialize)]
pub struct Pending {
    id: String,
    text: String,
}

impl Archive {
    fn open(&self) -> rusqlite::Result<Connection> {
        let db = Connection::open(self.0.join("remark-pictures.sqlite3"))?;
        db.execute_batch(
            "PRAGMA auto_vacuum=FULL;
             PRAGMA secure_delete=ON;
             CREATE TABLE IF NOT EXISTS pictures (
                 id TEXT PRIMARY KEY, host TEXT NOT NULL, thread TEXT,
                 pending TEXT, jpeg BLOB NOT NULL, score INTEGER, threshold INTEGER
             );
             CREATE INDEX IF NOT EXISTS by_thread ON pictures(host, thread);",
        )?;
        Ok(db)
    }

    pub fn keep(
        &self,
        host: &str,
        text: &str,
        picture: &str,
        report: &loki_core::slots::ScreenReport,
    ) -> Result<(), String> {
        let jpeg = picture
            .strip_prefix(JPEG)
            .and_then(|encoded| STANDARD.decode(encoded).ok())
            .ok_or("無法讀取主動搭話的截圖")?;
        std::fs::create_dir_all(&self.0).map_err(|e| e.to_string())?;
        let id = format!("remark-{}", Uuid::new_v4().simple());
        self.open()
            .and_then(|db| {
                db.execute(
                    "INSERT INTO pictures (id,host,pending,jpeg,score,threshold) VALUES (?,?,?,?,?,?)",
                    params![id, host, text, jpeg, report.score, report.threshold],
                )
            })
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    fn pending(&self, host: &str) -> rusqlite::Result<Vec<Pending>> {
        if !self.0.join("remark-pictures.sqlite3").exists() {
            return Ok(vec![]);
        }
        let db = self.open()?;
        let mut rows = db.prepare("SELECT id,pending FROM pictures WHERE host=? AND thread IS NULL ORDER BY rowid LIMIT 50")?;
        rows.query_map([host], |row| {
            Ok(Pending {
                id: row.get(0)?,
                text: row.get(1)?,
            })
        })?
        .collect()
    }

    fn bind(&self, host: &str, id: &str, thread: &str) -> rusqlite::Result<()> {
        self.open()?.execute(
            "UPDATE pictures SET pending=NULL, thread=? WHERE host=? AND id=? AND thread IS NULL",
            params![thread, host, id],
        )?;
        Ok(())
    }

    fn picture(&self, host: &str, id: &str, thread: &str) -> rusqlite::Result<Option<Attachment>> {
        self.open()?
            .query_row(
                "SELECT jpeg,score,threshold FROM pictures WHERE host=? AND id=? AND thread=?",
                params![host, id, thread],
                |row| {
                    Ok(Attachment {
                        jpeg: format!("{JPEG}{}", STANDARD.encode(row.get::<_, Vec<u8>>(0)?)),
                        score: row.get(1)?,
                        threshold: row.get(2)?,
                    })
                },
            )
            .optional()
    }

    fn forget(&self, host: &str, thread: &str) -> rusqlite::Result<()> {
        self.open()?.execute(
            "DELETE FROM pictures WHERE host=? AND thread=?",
            params![host, thread],
        )?;
        Ok(())
    }

    fn threads(&self, host: &str) -> rusqlite::Result<Vec<String>> {
        if !self.0.join("remark-pictures.sqlite3").exists() {
            return Ok(vec![]);
        }
        let db = self.open()?;
        let mut rows =
            db.prepare("SELECT DISTINCT thread FROM pictures WHERE host=? AND thread IS NOT NULL")?;
        rows.query_map([host], |row| row.get(0))?.collect()
    }
}

fn main_only(window: &tauri::WebviewWindow) -> Result<(), String> {
    if window.label() == "main" {
        Ok(())
    } else {
        Err("請從主視窗讀取主動搭話".into())
    }
}

#[tauri::command]
pub async fn pending_remarks(
    window: tauri::WebviewWindow,
    archive: State<'_, Archive>,
    host: String,
) -> Result<Vec<Pending>, String> {
    main_only(&window)?;
    archive.pending(&host).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn bind_remark(
    window: tauri::WebviewWindow,
    archive: State<'_, Archive>,
    host: String,
    id: String,
    thread: String,
) -> Result<(), String> {
    main_only(&window)?;
    if !thread.starts_with("remarks-") {
        return Err("主動搭話的對話編號不符".into());
    }
    archive.bind(&host, &id, &thread).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn remark_picture(
    window: tauri::WebviewWindow,
    archive: State<'_, Archive>,
    host: String,
    id: String,
    thread: String,
) -> Result<Option<Attachment>, String> {
    main_only(&window)?;
    archive
        .picture(&host, &id, &thread)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn remark_threads(
    window: tauri::WebviewWindow,
    archive: State<'_, Archive>,
    host: String,
) -> Result<Vec<String>, String> {
    main_only(&window)?;
    archive.threads(&host).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn forget_remarks(
    window: tauri::WebviewWindow,
    watch: State<'_, crate::watch::Watch>,
    shell: State<'_, tokio::sync::Mutex<crate::shell::Shell>>,
    archive: State<'_, Archive>,
    host: String,
    thread: String,
) -> Result<(), String> {
    main_only(&window)?;
    if !thread.starts_with("remarks-") {
        return Err("主動搭話的對話編號不符".into());
    }
    archive.forget(&host, &thread).map_err(|e| e.to_string())?;
    if shell.lock().await.seeing_host() == host {
        watch.clear_archived_preview();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn photos_survive_restarts_and_only_the_deleted_thread_loses_them() {
        let dir = tempfile::tempdir().unwrap();
        let archive = Archive(dir.path().into());
        let a = format!("{JPEG}{}", STANDARD.encode(b"first-screen"));
        let b = format!("{JPEG}{}", STANDARD.encode(b"second-screen"));
        let report = loki_core::slots::ScreenReport {
            score: Some(5),
            threshold: Some(3),
            ..Default::default()
        };
        archive.keep("one", "早安", &a, &report).unwrap();
        archive.keep("one", "午安", &b, &report).unwrap();
        archive.keep("two", "晚安", &b, &report).unwrap();
        let entries = archive.pending("one").unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].text, "早安");
        for line in &entries {
            archive.bind("one", &line.id, "remarks-a").unwrap();
        }
        let other = archive.pending("two").unwrap().remove(0);
        archive.bind("two", &other.id, "remarks-a").unwrap();
        let archive = Archive(dir.path().into());
        assert!(archive.pending("one").unwrap().is_empty());
        assert_eq!(archive.threads("one").unwrap(), ["remarks-a"]);
        assert_eq!(
            archive.picture("one", &entries[0].id, "remarks-a").unwrap(),
            Some(Attachment {
                jpeg: a,
                score: Some(5),
                threshold: Some(3)
            })
        );
        assert_eq!(
            archive.picture("one", &entries[1].id, "remarks-a").unwrap(),
            Some(Attachment {
                jpeg: b.clone(),
                score: Some(5),
                threshold: Some(3)
            })
        );
        archive.forget("one", "remarks-a").unwrap();
        assert!(archive.threads("one").unwrap().is_empty());
        assert!(
            archive
                .picture("one", &entries[1].id, "remarks-a")
                .unwrap()
                .is_none()
        );
        assert_eq!(
            archive.picture("two", &other.id, "remarks-a").unwrap(),
            Some(Attachment {
                jpeg: b,
                score: Some(5),
                threshold: Some(3)
            })
        );
    }
}
