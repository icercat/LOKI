//! Hosts Loki over WebSocket. A library, so the desktop app can run the same
//! host in-process that `loki-server` runs on its own.

mod config;
mod host;
mod socket;

pub use config::{
    ConfigError, HostConfig, SECRETS_FILE, ServerConfig, default_data_dir, load_personality,
    load_secrets, store_secret,
};
pub use host::{Host, HostError, HostOptions, open_configured_store};
pub use loki_stores::StorageConfig;
