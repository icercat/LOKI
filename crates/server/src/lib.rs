//! Hosts Loki over WebSocket. A library, so the desktop app can run the same
//! host in-process that `loki-server` runs on its own.

pub mod audience;
mod compression;
mod config;
mod control;
mod discovery;
mod extensions;
pub mod forms;
mod guard;
mod host;
mod inbox;
mod knowledge;
mod network;
mod picture;
pub mod prompts;
mod remote;
mod settings;
mod socket;
pub mod stress;
pub mod vram_budget;

pub use config::{
    ConfigError, HostConfig, SECRETS_FILE, ServerConfig, default_data_dir, load_personality,
    load_secrets, store_secret,
};
pub use control::{
    Action, Control, OnlyOne, Presence, ServerState, TRAY_LOCK_FILE, Ticket, address_for_devices,
    ask, ask_tray_to_close, is_outdated, is_tray_to_close, presence,
};
pub use discovery::{FoundHost, find_hosts};
pub use guard::{exam_result, examine_reviewer};
pub use host::{Host, HostError, HostOptions, check_dream, open_configured_store};
pub use loki_stores::StorageConfig;
pub use network::network_address;
pub use settings::{SettingError, change_table, check_settings, get_setting, set_setting};
