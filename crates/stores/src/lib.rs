//! The storage adapters, chosen by `kind` in the `[storage]` config table.

#[macro_use]
mod adapter;
mod dreams;
mod error;
mod postgres;
mod sqlite;

use std::{path::Path, sync::Arc};

use loki_core::{Store, StoreError};
use serde::{Deserialize, Serialize};

pub use postgres::Postgres;
pub use sqlite::Sqlite;

pub const DATABASE_FILE: &str = "loki.db";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum StorageConfig {
    /// One file in the data folder.
    Sqlite {},
    Postgres {
        /// Names the secret that holds the address, because it has a password in it.
        url_env: String,
        /// Loki's tables stay in a schema of their own.
        #[serde(default = "default_schema")]
        schema: String,
    },
}

impl Default for StorageConfig {
    fn default() -> Self {
        Self::Sqlite {}
    }
}

fn default_schema() -> String {
    "loki".into()
}

/// Opens the chosen database and brings its tables up to date. `secret` looks
/// up an environment variable.
pub async fn open_store(
    config: &StorageConfig,
    data_dir: &Path,
    secret: &(dyn Fn(&str) -> Option<String> + Sync),
) -> Result<Arc<dyn Store>, StoreError> {
    Ok(match config {
        StorageConfig::Sqlite {} => Arc::new(Sqlite::open(&data_dir.join(DATABASE_FILE))?),
        StorageConfig::Postgres { url_env, schema } => {
            let url = secret(url_env)
                .ok_or_else(|| StoreError::Config(format!("url_env: {url_env} is not set")))?;
            Arc::new(Postgres::connect(&url, schema).await?)
        }
    })
}
