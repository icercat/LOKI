//! One file in the data folder. Calls are synchronous and short; each runs in
//! microseconds to a few milliseconds, so async callers run them directly.

mod conversations;
mod devices;
mod dreams;
mod knowledge;
mod memories;
mod turns;

use std::{
    path::Path,
    sync::{Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};

use rusqlite::{Connection, ErrorCode, TransactionBehavior};

use crate::error::Fail;
use loki_core::StoreError;

/// How long another process may take with the file.
const PATIENCE: Duration = Duration::from_secs(5);
const MIGRATIONS: &[&str] = &[
    include_str!("schema.sql"),
    include_str!("memories.sql"),
    include_str!("dreams.sql"),
    include_str!("knowledge.sql"),
];

fn version_of(connection: &Connection) -> rusqlite::Result<usize> {
    connection.pragma_query_value(None, "user_version", |row| row.get(0))
}

/// `busy_timeout` does not cover this change of a new file: when two make it
/// at once, one of them is refused right away.
fn log_ahead(connection: &Connection) -> rusqlite::Result<()> {
    let begun = Instant::now();
    loop {
        match connection.pragma_update(None, "journal_mode", "WAL") {
            Err(error)
                if error.sqlite_error_code() == Some(ErrorCode::DatabaseBusy)
                    && begun.elapsed() < PATIENCE =>
            {
                std::thread::sleep(Duration::from_millis(10));
            }
            done => return done,
        }
    }
}

/// Holds the file from the first look on: another process, such as one that
/// adds a device, may be opening a new one at the same moment.
fn migrate(connection: &mut Connection) -> Result<(), Fail> {
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let version = version_of(&transaction)?;
    if version > MIGRATIONS.len() {
        return Err(StoreError::TooNew.into());
    }
    for sql in &MIGRATIONS[version..] {
        transaction.execute_batch(sql)?;
    }
    transaction.pragma_update(None, "user_version", MIGRATIONS.len())?;
    Ok(transaction.commit()?)
}

pub struct Sqlite {
    connection: Mutex<Connection>,
}

impl Sqlite {
    /// Inspect without migrating or creating the user's database. A schema
    /// number alone is insufficient if an interrupted migration or another
    /// application left different tables in this file.
    pub fn matches_release(path: &Path, expected: usize) -> rusqlite::Result<bool> {
        use rusqlite::OpenFlags;
        if expected == 0 || expected > MIGRATIONS.len() {
            return Ok(false);
        }
        let actual = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        actual.pragma_update(None, "trusted_schema", false)?;
        if version_of(&actual)? != expected {
            return Ok(false);
        }
        let reference = Connection::open_in_memory()?;
        for sql in &MIGRATIONS[..expected] {
            reference.execute_batch(sql)?;
        }
        fn schema(db: &Connection) -> rusqlite::Result<Vec<String>> {
            db.prepare("SELECT sql FROM sqlite_schema WHERE sql IS NOT NULL AND name NOT LIKE 'sqlite_%' ORDER BY type, name")?
                .query_map([], |row| Ok(row.get::<_,String>(0)?.replace("\r\n", "\n")))?
                .collect()
        }
        Ok(schema(&actual)? == schema(&reference)?
            && actual.query_row("PRAGMA quick_check(1)", [], |row| row.get::<_, String>(0))?
                == "ok"
            && actual
                .prepare("PRAGMA foreign_key_check")?
                .query([])?
                .next()?
                .is_none())
    }

    pub fn open(path: &Path) -> Result<Self, StoreError> {
        Ok(Self::prepare(Connection::open(path).map_err(Fail::from)?)?)
    }

    pub fn in_memory() -> Result<Self, StoreError> {
        Ok(Self::prepare(
            Connection::open_in_memory().map_err(Fail::from)?,
        )?)
    }

    fn prepare(mut connection: Connection) -> Result<Self, Fail> {
        connection.busy_timeout(PATIENCE)?;
        log_ahead(&connection)?;
        connection.pragma_update(None, "synchronous", "NORMAL")?;
        connection.pragma_update(None, "foreign_keys", true)?;

        if version_of(&connection)? != MIGRATIONS.len() {
            migrate(&mut connection)?;
        }
        Ok(Self {
            connection: Mutex::new(connection),
        })
    }

    /// The host locks the data folder, which covers this file too.
    #[allow(clippy::unused_self)]
    fn claim(&self) -> Result<(), Fail> {
        Ok(())
    }

    #[allow(clippy::unused_self)]
    fn release(&self) {}

    /// A panic while holding the lock rolls its transaction back, so the
    /// connection stays usable.
    fn lock(&self) -> MutexGuard<'_, Connection> {
        self.connection
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }
}

adapter!(Sqlite;);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recovery_checks_schema_and_integrity_without_creating_or_migrating() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("test.db");
        let check = || Sqlite::matches_release(&path, 4).unwrap_or(false);
        assert!(!check() && !path.exists());
        let db = Connection::open(&path).unwrap();
        for sql in &MIGRATIONS[..4] {
            db.execute_batch(sql).unwrap();
        }
        for v in [3, 5, 4] {
            db.pragma_update(None, "user_version", v).unwrap();
            assert_eq!(check(), v == 4);
            assert_eq!(version_of(&db).unwrap(), v);
        }
        db.execute_batch("DROP TABLE knowledge_seeds").unwrap();
        assert!(!check());
        drop(db);
        std::fs::write(&path, b"corrupted").unwrap();
        assert!(!check());
    }

    #[test]
    fn several_can_open_a_new_file_at_once() {
        for _ in 0..20 {
            let folder = tempfile::tempdir().unwrap();
            let path = folder.path().join("loki.db");
            std::thread::scope(|scope| {
                let opening: Vec<_> = (0..4)
                    .map(|_| scope.spawn(|| Sqlite::open(&path).map(|_| ())))
                    .collect();
                for opened in opening {
                    opened.join().unwrap().unwrap();
                }
            });
        }
    }
}
