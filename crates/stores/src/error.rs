//! What both adapters share: turning driver errors and rows into core's types.

use loki_core::StoreError;
use loki_protocol::{TurnStatus, TurnView};

/// Lets `?` accept driver errors, which core must not know about.
#[derive(Debug)]
pub(crate) struct Fail(StoreError);

impl From<Fail> for StoreError {
    fn from(fail: Fail) -> Self {
        fail.0
    }
}

impl From<StoreError> for Fail {
    fn from(error: StoreError) -> Self {
        Self(error)
    }
}

impl From<serde_json::Error> for Fail {
    fn from(error: serde_json::Error) -> Self {
        Self(StoreError::Corrupt(error.to_string()))
    }
}

impl From<rusqlite::Error> for Fail {
    fn from(error: rusqlite::Error) -> Self {
        Self(StoreError::Database(error.to_string()))
    }
}

impl From<tokio_postgres::Error> for Fail {
    fn from(error: tokio_postgres::Error) -> Self {
        // The driver's own text is only "db error" or "error connecting to server".
        let detail = match error.as_db_error() {
            Some(cause) => format!("{} ({})", cause.message(), cause.code().code()),
            None => match std::error::Error::source(&error) {
                Some(cause) => format!("{error}: {cause}"),
                None => error.to_string(),
            },
        };
        Self(StoreError::Database(detail))
    }
}

impl From<deadpool_postgres::PoolError> for Fail {
    fn from(error: deadpool_postgres::PoolError) -> Self {
        match error {
            deadpool_postgres::PoolError::Backend(error) => error.into(),
            other => Self(StoreError::Database(other.to_string())),
        }
    }
}

/// A turn as stored, before its status and JSON columns are checked.
pub(crate) struct RawTurn {
    pub view: TurnView,
    pub status: String,
    pub error: Option<String>,
    pub usage: Option<String>,
}

impl TryFrom<RawTurn> for TurnView {
    type Error = Fail;

    fn try_from(raw: RawTurn) -> Result<Self, Fail> {
        Ok(TurnView {
            status: TurnStatus::parse(&raw.status)
                .ok_or_else(|| StoreError::Corrupt(format!("turn status {}", raw.status)))?,
            error: raw.error.as_deref().map(serde_json::from_str).transpose()?,
            usage: raw.usage.as_deref().map(serde_json::from_str).transpose()?,
            ..raw.view
        })
    }
}
