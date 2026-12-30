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
    // Only this profile's devices can authenticate at its host.
    profile: Option<Box<Sqlite>>,
}

impl Sqlite {
    /// Both hosts can be open. Stable owns the canonical v4 user data, and
    /// must never see the lab's queue, credentials or vector representation.
    pub fn shared(library: &Path, profile: &Path) -> Result<Self, StoreError> {
        if library == profile
            || library.exists()
                && profile.exists()
                && library.canonicalize().ok() == profile.canonicalize().ok()
        {
            return Err(StoreError::Config("兩個版本的資料目錄必須分開".into()));
        }
        let main = Connection::open(library).map_err(Fail::from)?;
        let version = version_of(&main).map_err(Fail::from)?;
        if version != 0 && version != MIGRATIONS.len() {
            return Err(StoreError::Config(
                "請先用相容的穩定版開啟資料庫，預覽版不會遷移共用資料".into(),
            ));
        }
        let mut store = Self::prepare(main)?;
        let local = Self::open(profile)?;
        {
            let connection = store.lock();
            let file = profile
                .to_str()
                .ok_or_else(|| StoreError::Config("無法讀取預覽版目錄".into()))?;
            connection
                .execute("ATTACH DATABASE ?1 AS lab", [file])
                .map_err(Fail::from)?;
            connection
                .execute_batch(include_str!("preview.sql"))
                .map_err(Fail::from)?;
        }
        store.profile = Some(Box::new(local));
        Ok(store)
    }

    fn identities(&self) -> MutexGuard<'_, Connection> {
        self.profile.as_deref().unwrap_or(self).lock()
    }

    fn library_revision(&self) -> Option<u64> {
        self.profile.as_ref()?;
        self.lock()
            .query_row("PRAGMA main.data_version", [], |row| row.get(0))
            .ok()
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
            profile: None,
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

adapter!(Sqlite, library_revision;);

#[cfg(test)]
mod tests {
    use super::*;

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
