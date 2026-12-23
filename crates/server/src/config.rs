use std::{
    collections::HashMap,
    fs, io,
    net::SocketAddr,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};
use thiserror::Error;
use toml::Table;

const CONFIG_FILE: &str = "config.toml";
const PERSONALITY_FILE: &str = "personality.md";
/// API keys live here, beside the config file, readable by the owner only.
pub const SECRETS_FILE: &str = ".env";

const DEFAULT_CONFIG: &str = include_str!("default_config.toml");
const DEFAULT_PERSONALITY: &str = include_str!("default_personality.md");

#[derive(Debug, Error)]
pub enum ConfigError {
    #[error("{path}: {source}")]
    Io { path: PathBuf, source: io::Error },
    #[error("{path}: {message}")]
    Invalid { path: PathBuf, message: String },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HostConfig {
    pub server: ServerConfig,
    pub model: Table,
    pub context: Table,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ServerConfig {
    pub listen: SocketAddr,
    /// Extra web origins that may connect, beyond the desktop app itself.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub allowed_origins: Vec<String>,
}

pub fn default_data_dir() -> Option<PathBuf> {
    dirs::data_dir().map(|folder| folder.join("Loki"))
}

fn io_error(path: &Path) -> impl FnOnce(io::Error) -> ConfigError {
    let path = path.to_owned();
    move |source| ConfigError::Io { path, source }
}

fn read_or_create(path: &Path, default: &str) -> Result<String, ConfigError> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(text),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            fs::write(path, default).map_err(io_error(path))?;
            Ok(default.to_owned())
        }
        Err(error) => Err(io_error(path)(error)),
    }
}

impl HostConfig {
    pub fn path(data_dir: &Path) -> PathBuf {
        data_dir.join(CONFIG_FILE)
    }

    /// Writes a commented default on first run.
    pub fn load(data_dir: &Path) -> Result<Self, ConfigError> {
        let path = Self::path(data_dir);
        let text = read_or_create(&path, DEFAULT_CONFIG)?;
        toml::from_str(&text).map_err(|error| ConfigError::Invalid {
            message: error.message().to_owned(),
            path,
        })
    }

    /// Writes beside the file first, so a crash never leaves half a config.
    pub fn save(&self, data_dir: &Path) -> Result<(), ConfigError> {
        let path = Self::path(data_dir);
        let text = toml::to_string_pretty(self).map_err(|error| ConfigError::Invalid {
            path: path.clone(),
            message: error.to_string(),
        })?;
        let draft = path.with_extension("toml.new");
        fs::write(&draft, text).map_err(io_error(&draft))?;
        fs::rename(&draft, &path).map_err(io_error(&path))
    }
}

pub(crate) fn load_personality(data_dir: &Path) -> Result<String, ConfigError> {
    let text = read_or_create(&data_dir.join(PERSONALITY_FILE), DEFAULT_PERSONALITY)?;
    Ok(text.trim().to_owned())
}

/// Apps opened from Finder or the Start menu do not see shell variables, so
/// the file beside the config is read too. The real environment wins.
pub(crate) fn load_secrets(data_dir: &Path) -> Result<HashMap<String, String>, ConfigError> {
    let path = data_dir.join(SECRETS_FILE);
    if !path.exists() {
        return Ok(HashMap::new());
    }
    let invalid = |_: dotenvy::Error| ConfigError::Invalid {
        path: path.clone(),
        // The parser's own message would quote the line, key included.
        message: "expected lines like NAME=value".into(),
    };
    dotenvy::from_path_iter(&path)
        .map_err(invalid)?
        .collect::<Result<_, _>>()
        .map_err(invalid)
}
