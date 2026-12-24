//! One file in the data folder. Calls are synchronous and short; each runs in
//! microseconds to a few milliseconds, so async callers run them directly.

mod conversations;
mod devices;
mod dreams;
mod memories;
mod turns;

use std::{
    path::Path,
    sync::{Mutex, MutexGuard, PoisonError},
    time::Duration,
};

use rusqlite::Connection;

use crate::error::Fail;
use loki_core::StoreError;

const MIGRATIONS: &[&str] = &[
    include_str!("schema.sql"),
    include_str!("memories.sql"),
    include_str!("dreams.sql"),
];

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
        connection.busy_timeout(Duration::from_secs(5))?;
        connection.pragma_update(None, "journal_mode", "WAL")?;
        connection.pragma_update(None, "synchronous", "NORMAL")?;
        connection.pragma_update(None, "foreign_keys", true)?;

        let version: usize =
            connection.pragma_query_value(None, "user_version", |row| row.get(0))?;
        if version > MIGRATIONS.len() {
            return Err(StoreError::TooNew.into());
        }
        for (index, sql) in MIGRATIONS.iter().enumerate().skip(version) {
            let transaction = connection.transaction()?;
            transaction.execute_batch(sql)?;
            transaction.pragma_update(None, "user_version", index + 1)?;
            transaction.commit()?;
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
