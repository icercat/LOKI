//! Hosts Loki over WebSocket. A library, so the desktop app can run the same
//! host in-process that `loki-server` runs on its own.

mod config;
mod host;
mod socket;

pub use config::{
    ConfigError, HostConfig, SECRETS_FILE, ServerConfig, default_data_dir, load_secrets,
    store_secret,
};
pub use host::{DATABASE_FILE, Host, HostError, HostOptions};
