use std::{
    collections::HashMap,
    fs,
    io::{self, Write},
    net::SocketAddr,
    path::{Path, PathBuf},
};

use loki_stores::StorageConfig;
use serde::{Deserialize, Serialize};
use thiserror::Error;
use toml::Table;
use toml_edit::{DocumentMut, Item};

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
    /// Files from before this table existed mean SQLite.
    #[serde(default)]
    pub storage: StorageConfig,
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

    /// Replaces the `[model]` table and leaves the rest of the file, comments
    /// included, as the owner wrote it.
    pub fn replace_model(data_dir: &Path, model: &Table) -> Result<(), ConfigError> {
        let path = Self::path(data_dir);
        let invalid = |message: String| ConfigError::Invalid {
            path: path.clone(),
            message,
        };
        let text = read_or_create(&path, DEFAULT_CONFIG)?;
        let mut document: DocumentMut = text
            .parse()
            .map_err(|error: toml_edit::TomlError| invalid(error.message().to_owned()))?;
        let replacement: DocumentMut = toml::to_string(model)
            .map_err(|error| invalid(error.to_string()))?
            .parse()
            .map_err(|error: toml_edit::TomlError| invalid(error.message().to_owned()))?;

        let mut table = replacement.as_table().clone();
        if let Some(current) = document.get("model").and_then(Item::as_table) {
            *table.decor_mut() = current.decor().clone();
            if let Some(position) = current.position() {
                table.set_position(position);
            }
        }
        document["model"] = Item::Table(table);
        write_whole(&path, &document.to_string(), false)
    }
}

/// Writes beside the file first, so a crash never leaves half of it.
fn write_whole(path: &Path, text: &str, owner_only: bool) -> Result<(), ConfigError> {
    let mut name = path.file_name().unwrap_or_default().to_owned();
    name.push(".new");
    let draft = path.with_file_name(name);
    // A leftover draft would keep its old permissions.
    match fs::remove_file(&draft) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => {
            return Err(io_error(&draft)(error));
        }
        _ => {}
    }
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    if owner_only {
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    }
    #[cfg(not(unix))]
    let _ = owner_only;
    options
        .open(&draft)
        .and_then(|mut file| file.write_all(text.as_bytes()))
        .map_err(io_error(&draft))?;
    fs::rename(&draft, path).map_err(io_error(path))
}

/// Empty when there is no file. Windows editors may start it with a byte order
/// mark, which would otherwise become part of the first name.
fn read_secrets(path: &Path) -> Result<String, ConfigError> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(text.trim_start_matches('\u{feff}').to_owned()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(String::new()),
        Err(error) => Err(io_error(path)(error)),
    }
}

/// Sets one line of the secrets file, or removes it when `value` is `None`.
pub fn store_secret(data_dir: &Path, name: &str, value: Option<&str>) -> Result<(), ConfigError> {
    let path = data_dir.join(SECRETS_FILE);
    if value.is_some_and(|value| value.contains('\'') || value.contains(char::is_control)) {
        return Err(ConfigError::Invalid {
            path,
            message: format!("{name} must not contain quotes or line breaks"),
        });
    }
    let current = read_secrets(&path)?;
    let names_it = |line: &&str| {
        line.trim_start()
            .trim_start_matches("export ")
            .split_once('=')
            .is_some_and(|(key, _)| key.trim() == name)
    };
    let mut lines: Vec<String> = current
        .lines()
        .filter(|line| !names_it(line))
        .map(str::to_owned)
        .collect();
    if let Some(value) = value {
        lines.push(format!("{name}='{value}'"));
    }
    let text = lines
        .into_iter()
        .map(|line| line + "\n")
        .collect::<String>();
    write_whole(&path, &text, true)
}

pub(crate) fn load_personality(data_dir: &Path) -> Result<String, ConfigError> {
    let text = read_or_create(&data_dir.join(PERSONALITY_FILE), DEFAULT_PERSONALITY)?;
    Ok(text.trim().to_owned())
}

/// Apps opened from Finder or the Start menu do not see shell variables, so
/// the file beside the config is read too. The real environment wins.
pub fn load_secrets(data_dir: &Path) -> Result<HashMap<String, String>, ConfigError> {
    let path = data_dir.join(SECRETS_FILE);
    let text = read_secrets(&path)?;
    let invalid = |_: dotenvy::Error| ConfigError::Invalid {
        path: path.clone(),
        // The parser's own message would quote the line, key included.
        message: "expected lines like NAME=value".into(),
    };
    dotenvy::from_read_iter(text.as_bytes())
        .collect::<Result<_, _>>()
        .map_err(invalid)
}

/// The environment wins over the secrets file.
pub(crate) fn secret_from(secrets: &HashMap<String, String>, name: &str) -> Option<String> {
    std::env::var(name)
        .ok()
        .or_else(|| secrets.get(name).cloned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn storage_is_sqlite_unless_the_file_says_otherwise() {
        let folder = tempfile::tempdir().unwrap();
        let load = |storage: &str| {
            let text =
                format!("{storage}\n[server]\nlisten = \"127.0.0.1:0\"\n[model]\n[context]\n");
            fs::write(HostConfig::path(folder.path()), text).unwrap();
            HostConfig::load(folder.path()).map(|config| config.storage)
        };
        assert_eq!(load("").unwrap(), StorageConfig::Sqlite {});
        assert_eq!(
            load("[storage]\nkind = \"postgres\"\nurl_env = \"X\"").unwrap(),
            StorageConfig::Postgres {
                url_env: "X".into(),
                schema: "loki".into()
            }
        );
        let error = load("[storage]\nkind = \"postgres\"").unwrap_err();
        assert!(error.to_string().contains("url_env"), "{error}");
        assert!(load("[storage]\nkind = \"sqlite\"\npath = \"x\"").is_err());
        assert!(load("[storage]\nkind = \"mysql\"").is_err());
    }

    #[test]
    fn replacing_the_model_keeps_the_owners_comments() {
        let folder = tempfile::tempdir().unwrap();
        let before = HostConfig::load(folder.path()).unwrap();
        let model: Table = toml::from_str("kind = \"openai_compatible\"\nmodel = \"m\"").unwrap();
        HostConfig::replace_model(folder.path(), &model).unwrap();

        let after = HostConfig::load(folder.path()).unwrap();
        assert_eq!(after.model, model);
        assert_eq!(after.context, before.context);
        let text = fs::read_to_string(HostConfig::path(folder.path())).unwrap();
        assert!(text.contains("# Loki 的設定"));
        assert!(text.contains("# api_key_env"));
        assert!(text.find("[model]") < text.find("[context]"));
    }

    #[test]
    fn a_secret_is_set_replaced_and_removed_without_touching_others() {
        let folder = tempfile::tempdir().unwrap();
        fs::write(
            folder.path().join(SECRETS_FILE),
            "\u{feff}OTHER=1\nKEY=old\n",
        )
        .unwrap();
        store_secret(folder.path(), "KEY", Some("a b$#c")).unwrap();
        let secrets = load_secrets(folder.path()).unwrap();
        assert_eq!(secrets["KEY"], "a b$#c");
        assert_eq!(secrets["OTHER"], "1");

        store_secret(folder.path(), "KEY", None).unwrap();
        let secrets = load_secrets(folder.path()).unwrap();
        assert!(!secrets.contains_key("KEY") && secrets.contains_key("OTHER"));
        assert!(store_secret(folder.path(), "KEY", Some("a\nB=1")).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn only_the_owner_can_read_secrets() {
        use std::os::unix::fs::PermissionsExt;
        let folder = tempfile::tempdir().unwrap();
        store_secret(folder.path(), "KEY", Some("value")).unwrap();
        let file = fs::metadata(folder.path().join(SECRETS_FILE)).unwrap();
        assert_eq!(file.permissions().mode() & 0o077, 0);
    }
}
