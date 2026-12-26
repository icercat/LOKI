//! A private Client attachment store. Only a pending caption crosses the socket.
//! Evict JPEG payloads oldest first. Captions, pending delivery and scores survive.
use std::path::PathBuf;

use base64::{Engine, engine::general_purpose::STANDARD};
use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;
use tauri::State;
use uuid::Uuid;

const PICTURE_LIMIT: i64 = 1024 * 1024 * 1024;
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
        self.save(host, text, &jpeg, report, PICTURE_LIMIT)
            .map_err(|e| e.to_string())
    }

    fn save(
        &self,
        host: &str,
        text: &str,
        jpeg: &[u8],
        report: &loki_core::slots::ScreenReport,
        limit: i64,
    ) -> rusqlite::Result<()> {
        let mut db = self.open()?;
        let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        tx.execute(
            "INSERT INTO pictures (id,host,pending,jpeg,score,threshold) VALUES (?,?,?,?,?,?)",
            params![
                format!("remark-{}", Uuid::new_v4().simple()),
                host,
                text,
                jpeg,
                report.score,
                report.threshold
            ],
        )?;
        Self::trim(&tx, limit)?;
        tx.commit()
    }

    // SQLite reads the stored BLOB length from the record header. Only update
    // rows outside the newest prefix, including captions still awaiting sync.
    fn trim(db: &Connection, limit: i64) -> rusqlite::Result<()> {
        let total: i64 = db.query_row(
            "SELECT coalesce(sum(length(jpeg)),0) FROM pictures",
            [],
            |row| row.get(0),
        )?;
        if total > limit {
            db.execute(
                "UPDATE pictures SET jpeg=x'' WHERE rowid IN (
                     SELECT rowid FROM (
                         SELECT rowid, sum(length(jpeg)) OVER (ORDER BY rowid DESC) AS bytes
                         FROM pictures WHERE length(jpeg)>0
                     ) WHERE bytes>?
                 )",
                [limit],
            )?;
        }
        Ok(())
    }

    pub fn enforce_limit(&self) -> rusqlite::Result<()> {
        if self.0.join("remark-pictures.sqlite3").is_file() {
            let mut db = self.open()?;
            let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            Self::trim(&tx, PICTURE_LIMIT)?;
            tx.commit()?;
        }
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
                        jpeg: match row.get::<_, Vec<u8>>(0)? {
                            bytes if bytes.is_empty() => String::new(),
                            bytes => format!("{JPEG}{}", STANDARD.encode(bytes)),
                        },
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
    fn cap_keeps_the_newest_whole_images_across_hosts_and_preserves_text() {
        let dir = tempfile::tempdir().unwrap();
        let archive = Archive(dir.path().into());
        let report = loki_core::slots::ScreenReport {
            score: Some(6),
            threshold: Some(4),
            ..Default::default()
        };
        let manual = dir.path().join("manual.jpg");
        std::fs::write(&manual, b"personal").unwrap();
        archive.save("one", "first", b"abc", &report, 8).unwrap();
        archive.save("two", "second", b"12345", &report, 8).unwrap();
        let first = archive.pending("one").unwrap().remove(0);
        archive.bind("one", &first.id, "remarks-a").unwrap();
        assert!(
            !archive
                .picture("one", &first.id, "remarks-a")
                .unwrap()
                .unwrap()
                .jpeg
                .is_empty()
        );
        archive.save("one", "third", b"6789", &report, 8).unwrap();
        let old = archive
            .picture("one", &first.id, "remarks-a")
            .unwrap()
            .unwrap();
        assert_eq!(
            (old.jpeg.as_str(), old.score, old.threshold),
            ("", Some(6), Some(4))
        );
        let second = archive.pending("two").unwrap().remove(0);
        assert_eq!(second.text, "second");
        archive.bind("two", &second.id, "remarks-b").unwrap();
        assert!(
            archive
                .picture("two", &second.id, "remarks-b")
                .unwrap()
                .unwrap()
                .jpeg
                .is_empty()
        );
        let db = archive.open().unwrap();
        assert_eq!(
            db.query_row("SELECT sum(length(jpeg)) FROM pictures", [], |r| r
                .get::<_, i64>(0))
                .unwrap(),
            4
        );
        Archive::trim(&db, 3).unwrap();
        assert_eq!(archive.pending("one").unwrap()[0].text, "third");
        assert_eq!(std::fs::read(manual).unwrap(), b"personal");
    }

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
