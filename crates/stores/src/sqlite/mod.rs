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
