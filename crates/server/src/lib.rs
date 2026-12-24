//! Hosts Loki over WebSocket. A library, so the desktop app can run the same
//! host in-process that `loki-server` runs on its own.

mod config;
mod guard;
mod host;
mod inbox;
mod network;
mod picture;
mod socket;

pub use config::{
    ConfigError, HostConfig, SECRETS_FILE, ServerConfig, default_data_dir, load_personality,
    load_secrets, store_secret,
};
pub use guard::{exam_result, examine_reviewer};
pub use host::{Host, HostError, HostOptions, check_dream, is_in_use, open_configured_store};
pub use loki_stores::StorageConfig;
pub use network::network_address;
