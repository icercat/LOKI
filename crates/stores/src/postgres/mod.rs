//! A PostgreSQL server, for a host that keeps its data elsewhere.

mod conversations;
mod devices;
mod dreams;
mod knowledge;
mod memories;
mod turns;

use std::{
    borrow::Cow,
    sync::Arc,
    time::{Duration, Instant},
};

use deadpool_postgres::{Manager, ManagerConfig, Pool, RecyclingMethod, Runtime};
use loki_core::StoreError;
use tokio::sync::Mutex;
use tokio_postgres::Config;
use tokio_postgres_rustls::MakeRustlsConnect;

use crate::error::Fail;

const MIGRATIONS: &[&str] = &[
    include_str!("schema.sql"),
    include_str!("memories.sql"),
    include_str!("dreams.sql"),
    include_str!("knowledge.sql"),
];
const CONNECTIONS: usize = 4;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// A host that just stopped may need a moment to let go.
const CLAIM_PATIENCE: Duration = Duration::from_secs(3);
/// Without these a vanished network holds a connection, and with it the claim,
/// for hours. The server gets the same limits as the client.
const SESSION: &str = "-c tcp_keepalives_idle=10 -c tcp_keepalives_interval=5 \
    -c tcp_keepalives_count=3 -c lock_timeout=10000 -c statement_timeout=30000";

pub struct Postgres {
    pool: Pool,
    config: Config,
    tls: MakeRustlsConnect,
    schema: String,
    /// The session that holds the claim. `None` until claimed.
    claim: Mutex<Option<tokio_postgres::Client>>,
}

/// PostgreSQL text cannot hold NUL, which a model may still produce.
fn clean(text: &str) -> Cow<'_, str> {
    if text.contains('\0') {
        Cow::Owned(text.replace('\0', ""))
    } else {
        Cow::Borrowed(text)
    }
}

fn valid_schema(name: &str) -> bool {
    name.len() <= 63
        && name.starts_with(|c: char| c.is_ascii_lowercase() || c == '_')
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

/// `ring` is what the model client already links; the alternative needs a C
/// toolchain on every machine that builds Loki.
#[expect(
    deprecated,
    reason = "no post-quantum key exchange, which PostgreSQL does not need"
)]
fn tls() -> Result<MakeRustlsConnect, StoreError> {
    let mut roots = rustls::RootCertStore::empty();
    roots.add_parsable_certificates(rustls_native_certs::load_native_certs().certs);
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let config = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|error| StoreError::Config(error.to_string()))?
        .with_root_certificates(roots)
        .with_no_client_auth();
    Ok(MakeRustlsConnect::new(config))
}

impl Postgres {
    /// Needs a direct connection: a pooler in transaction mode breaks the claim.
    pub async fn connect(url: &str, schema: &str) -> Result<Self, StoreError> {
        if !valid_schema(schema) {
            return Err(StoreError::Config(
                "schema: use lowercase letters, digits and underscores".into(),
            ));
        }
        // The parser's own message could quote part of the password.
        let mut config: Config = url.parse().map_err(|_| {
            StoreError::Config(
                "the database address must look like postgres://user:password@host/database".into(),
            )
        })?;
        let options = format!(
            "{} {SESSION} -c search_path={schema}",
            config.get_options().unwrap_or_default()
        );
        config
            .options(options.trim())
            .application_name("loki")
            .connect_timeout(CONNECT_TIMEOUT)
            .keepalives_idle(Duration::from_secs(10))
            .keepalives_interval(Duration::from_secs(5))
            .keepalives_retries(3);

        let tls = tls()?;
        let manager = Manager::from_config(
            config.clone(),
            tls.clone(),
            ManagerConfig {
                recycling_method: RecyclingMethod::Fast,
            },
        );
        let pool = Pool::builder(manager)
            .max_size(CONNECTIONS)
            .runtime(Runtime::Tokio1)
            .wait_timeout(Some(CONNECT_TIMEOUT))
            .create_timeout(Some(CONNECT_TIMEOUT))
            .build()
            .map_err(|error| StoreError::Config(error.to_string()))?;
        let store = Self {
            pool,
            config,
            tls,
            schema: schema.to_owned(),
            claim: Mutex::new(None),
        };
        store.migrate().await?;
        Ok(store)
    }

    async fn migrate(&self) -> Result<(), Fail> {
        let mut client = self.pool.get().await?;
        let transaction = client.transaction().await?;
        transaction
            .execute(
                "SELECT pg_advisory_xact_lock(hashtextextended($1, 0))",
                &[&format!("loki-schema:{}", self.schema)],
            )
            .await?;
        // Looked up first: IF NOT EXISTS still demands the right to create.
        let has_schema = transaction
            .query_opt(
                "SELECT 1 FROM pg_namespace WHERE nspname = $1",
                &[&self.schema],
            )
            .await?
            .is_some();
        if !has_schema {
            transaction
                .batch_execute(&format!("CREATE SCHEMA {}", self.schema))
                .await?;
        }
        let has_version: bool = transaction
            .query_one(
                "SELECT to_regclass($1) IS NOT NULL",
                &[&format!("{}.loki_version", self.schema)],
            )
            .await?
            .try_get(0)?;
        if !has_version {
            transaction
                .batch_execute(
                    "CREATE TABLE loki_version (version BIGINT NOT NULL);
                     INSERT INTO loki_version VALUES (0)",
                )
                .await?;
        }
        let version: i64 = transaction
            .query_one("SELECT version FROM loki_version", &[])
            .await?
            .try_get(0)?;
        let version = usize::try_from(version)
            .map_err(|_| StoreError::Corrupt(format!("schema version {version}")))?;
        if version > MIGRATIONS.len() {
            return Err(StoreError::TooNew.into());
        }
        if version < MIGRATIONS.len() {
            for sql in &MIGRATIONS[version..] {
                transaction.batch_execute(sql).await?;
            }
            transaction
                .execute(
                    "UPDATE loki_version SET version = $1",
                    &[&(MIGRATIONS.len() as i64)],
                )
                .await?;
        }
        Ok(transaction.commit().await?)
    }

    async fn try_claim(&self) -> Result<Option<tokio_postgres::Client>, Fail> {
        let (client, connection) = self.config.connect(self.tls.clone()).await?;
        tokio::spawn(async move {
            if let Err(error) = connection.await {
                tracing::warn!(%error, "lost the session that holds the claim");
            }
        });
        let taken: bool = client
            .query_one(
                "SELECT pg_try_advisory_lock(hashtextextended($1, 0))",
                &[&format!("loki-host:{}", self.schema)],
            )
            .await?
            .try_get(0)?;
        Ok(taken.then_some(client))
    }

    async fn claim(&self) -> Result<(), Fail> {
        let mut claim = self.claim.lock().await;
        if claim.as_ref().is_some_and(|session| !session.is_closed()) {
            return Ok(());
        }
        let started = Instant::now();
        loop {
            if let Some(session) = self.try_claim().await? {
                *claim = Some(session);
                return Ok(());
            }
            if started.elapsed() > CLAIM_PATIENCE {
                return Err(StoreError::InUse.into());
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }

    async fn release(&self) {
        if let Some(session) = self.claim.lock().await.take() {
            // Closing the session would do it too, only a moment later.
            let _ = session
                .batch_execute("SELECT pg_advisory_unlock_all()")
                .await;
        }
    }

    /// A host whose claim was lost with its connection must win it back before
    /// touching the data again.
    async fn client(&self) -> Result<deadpool_postgres::Client, Fail> {
        {
            let mut claim = self.claim.lock().await;
            if claim.as_ref().is_some_and(|session| session.is_closed()) {
                *claim = Some(self.try_claim().await?.ok_or(StoreError::InUse)?);
            }
        }
        Ok(self.pool.get().await?)
    }
}

adapter!(Postgres; .await);

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_bad_address_is_refused_without_repeating_it() {
        let error = Postgres::connect("postgres://loki:hunter2@host:port/x", "loki")
            .await
            .err()
            .unwrap()
            .to_string();
        assert!(error.contains("must look like") && !error.contains("hunter2"));
        let error = Postgres::connect("postgres://host/x", "a; DROP")
            .await
            .err();
        assert!(matches!(error, Some(StoreError::Config(_))));
    }

    #[test]
    fn nul_is_dropped() {
        assert_eq!(clean("a\0b"), "ab");
        assert!(matches!(clean("ab"), Cow::Borrowed("ab")));
    }
}
