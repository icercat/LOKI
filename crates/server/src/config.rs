use std::{
    collections::HashMap,
    fs,
    io::{self, Write},
    net::SocketAddr,
    path::{Path, PathBuf},
};

use loki_providers::{CommandsConfig, ToolsConfig};
use loki_stores::StorageConfig;
use serde::{Deserialize, Serialize};
use thiserror::Error;
use toml::Table;
use toml_edit::{DocumentMut, Item};

pub(crate) const CONFIG_FILE: &str = "config.toml";
const PERSONALITY_FILE: &str = "personality.md";
/// API keys live here, beside the config file, readable by the owner only.
pub const SECRETS_FILE: &str = ".env";

const DEFAULT_CONFIG: &str = include_str!("default_config.toml");
const OMNI_CONFIG: &str = include_str!("qwen.toml");
/// The default personality used to end with this. It is no longer true.
const RETIRED_LINE: &str = "You can talk and remember this conversation. You cannot use tools, \
control devices, or recall other conversations.\n";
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
    /// Older files have none of these and get the defaults.
    #[serde(default)]
    pub memory: Table,
    #[serde(default)]
    pub voice: Table,
    #[serde(default)]
    pub hearing: Table,
    #[serde(default)]
    pub search: Table,
    #[serde(default)]
    pub tools: ToolsConfig,
    #[serde(default)]
    pub commands: CommandsConfig,
    #[serde(default)]
    pub dream: DreamConfig,
    #[serde(default)]
    pub reply: ReplyConfig,
}

/// Going through the day's conversations while nobody talks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct DreamConfig {
    pub enabled: bool,
    /// How long it has to be quiet first.
    pub idle_minutes: u32,
    /// Another model of the chat model's service. Empty for the same one.
    pub model: String,
}

impl Default for DreamConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            idle_minutes: 30,
            model: String::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct ReplyConfig {
    /// Charts, forms and the like. Describing them takes the model about 700 tokens.
    pub components: bool,
    /// Let ordinary conversations recall the text of past screen remarks.
    pub remember_remarks: bool,
}

impl Default for ReplyConfig {
    fn default() -> Self {
        Self {
            components: true,
            remember_remarks: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ServerConfig {
    pub listen: SocketAddr,
    /// The registered device allowed to edit settings on this host.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settings_device: Option<String>,
    /// Extra web origins that may connect, beyond the desktop app itself.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub allowed_origins: Vec<String>,
}

pub fn default_data_dir() -> Option<PathBuf> {
    dirs::data_dir().map(|folder| folder.join("Loki Omni"))
}

/// The path comes only from this host's profile or its process environment.
/// A development profile never silently opens the current user's library.
pub(crate) fn shared_library(folder: &Path) -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("LOKI_OMNI_LIBRARY_DIR") {
        return (!path.is_empty()).then(|| PathBuf::from(path));
    }
    if default_data_dir().as_deref() == Some(folder)
        && std::env::var_os("LOKI_OMNI_DATA_DIR").is_none()
    {
        return folder.parent().map(|p| p.join("Loki"));
    }
    None
}

/// The desktop and its CLI opt into the lab profile. Tooling that passes an
/// unrelated temporary directory keeps the self-contained scripted fixture.
fn initial_config(folder: &Path) -> &'static str {
    if default_data_dir().as_deref() == Some(folder)
        || std::env::var_os("LOKI_OMNI_DATA_DIR")
            .as_deref()
            .map(Path::new)
            == Some(folder)
    {
        OMNI_CONFIG
    } else {
        DEFAULT_CONFIG
    }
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
    /// Environment variables that hold Loki's own keys, which nothing it runs
    /// may see.
    pub fn key_names(&self) -> Vec<String> {
        let storage = match &self.storage {
            StorageConfig::Postgres { url_env, .. } => Some(url_env.clone()),
            StorageConfig::Sqlite {} => None,
        };
        [
            &self.model,
            &self.memory,
            &self.voice,
            &self.hearing,
            &self.search,
        ]
        .into_iter()
        .filter_map(|table| table.get("api_key_env")?.as_str().map(str::to_owned))
        .chain(storage)
        .collect()
    }

    pub fn path(data_dir: &Path) -> PathBuf {
        data_dir.join(CONFIG_FILE)
    }

    /// Writes a commented default on first run.
    pub fn load(data_dir: &Path) -> Result<Self, ConfigError> {
        let path = Self::path(data_dir);
        let text = read_or_create(&path, initial_config(data_dir))?;
        Self::parse(&path, &text)
    }

    /// The same, but a folder that nobody has used yet stays as it is.
    pub fn look(data_dir: &Path) -> Result<Self, ConfigError> {
        Self::parse(&Self::path(data_dir), &current_text(data_dir)?)
    }

    pub(crate) fn parse(path: &Path, text: &str) -> Result<Self, ConfigError> {
        toml::from_str(text).map_err(|error| invalid(path, error.message()))
    }

    /// Replaces one table, such as `[model]`, and leaves the rest of the file,
    /// comments included, as the owner wrote it.
    pub fn replace_table(data_dir: &Path, name: &str, table: &Table) -> Result<(), ConfigError> {
        let path = Self::path(data_dir);
        let text = with_table(&path, &current_text(data_dir)?, name, table)?;
        write_whole(&path, &text, false)
    }
}

fn invalid(path: &Path, message: &str) -> ConfigError {
    ConfigError::Invalid {
        path: path.to_owned(),
        message: message.to_owned(),
    }
}

/// What the config file says, or would say on first run.
pub(crate) fn current_text(data_dir: &Path) -> Result<String, ConfigError> {
    let path = HostConfig::path(data_dir);
    match fs::read_to_string(&path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            Ok(initial_config(data_dir).to_owned())
        }
        read => read.map_err(io_error(&path)),
    }
}

pub(crate) fn document(path: &Path, text: &str) -> Result<DocumentMut, ConfigError> {
    text.parse()
        .map_err(|error: toml_edit::TomlError| invalid(path, error.message()))
}

/// The text of a config file with one table replaced.
pub(crate) fn with_table(
    path: &Path,
    text: &str,
    name: &str,
    table: &Table,
) -> Result<String, ConfigError> {
    let mut whole = document(path, text)?;
    let table = toml::to_string(table).map_err(|error| invalid(path, &error.to_string()))?;
    let mut table = document(path, &table)?.as_table().clone();
    if let Some(current) = whole.get(name).and_then(Item::as_table) {
        *table.decor_mut() = current.decor().clone();
        if let Some(position) = current.position() {
            table.set_position(position);
        }
    }
    whole[name] = Item::Table(table);
    Ok(whole.to_string())
}

/// Writes beside the file first, so a crash never leaves half of it.
pub(crate) fn write_whole(path: &Path, text: &str, owner_only: bool) -> Result<(), ConfigError> {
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

pub fn load_personality(data_dir: &Path, instead: Option<&Path>) -> Result<String, ConfigError> {
    if let Some(path) = instead {
        let text = fs::read_to_string(path).map_err(io_error(path))?;
        return Ok(text.trim().to_owned());
    }
    let path = data_dir.join(PERSONALITY_FILE);
    let mut text = read_or_create(&path, DEFAULT_PERSONALITY)?;
    // Only a file nobody has edited is brought up to date.
    if text.strip_suffix(RETIRED_LINE) == Some(DEFAULT_PERSONALITY) {
        write_whole(&path, DEFAULT_PERSONALITY, false)?;
        text = DEFAULT_PERSONALITY.to_owned();
    }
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
    fn omni_profile_routes_models_through_the_host() {
        let config = HostConfig::parse(Path::new("qwen.toml"), OMNI_CONFIG).unwrap();
        assert_eq!(
            config.server.listen,
            "127.0.0.1:25656".parse::<SocketAddr>().unwrap()
        );
        assert_eq!(config.model["model"].as_str(), Some("Qwen/Qwen2.5-Omni-3B"));
        for slot in [&config.model, &config.voice, &config.hearing] {
            assert_eq!(slot["base_url"].as_str(), Some("http://127.0.0.1:18094/v1"));
        }
        assert_eq!(
            config.memory["model"].as_str(),
            Some("qwen3-embedding:0.6b")
        );
        assert!(config.commands.reviewer.is_empty() && config.dream.model.is_empty());
        assert_eq!(config.voice["model"].as_str(), Some("Qwen/Qwen2.5-Omni-3B"));
        assert_eq!(
            config.hearing["model"].as_str(),
            Some("Qwen/Qwen2.5-Omni-3B")
        );
        let folder = tempfile::tempdir().unwrap();
        fs::write(HostConfig::path(folder.path()), OMNI_CONFIG).unwrap();
        crate::check_settings(folder.path()).unwrap();
    }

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
        HostConfig::replace_table(folder.path(), "model", &model).unwrap();

        let after = HostConfig::load(folder.path()).unwrap();
        assert_eq!(after.model, model);
        assert_eq!(after.context, before.context);
        let text = fs::read_to_string(HostConfig::path(folder.path())).unwrap();
        assert!(text.contains("# Loki 的設定"));
        assert!(text.contains("# api_key_env"));
        assert!(text.find("[model]") < text.find("[context]"));
    }

    #[test]
    fn only_an_unedited_personality_is_brought_up_to_date() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join(PERSONALITY_FILE);
        fs::write(&path, format!("{DEFAULT_PERSONALITY}{RETIRED_LINE}")).unwrap();
        assert_eq!(
            load_personality(folder.path(), None).unwrap(),
            DEFAULT_PERSONALITY.trim()
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), DEFAULT_PERSONALITY);

        let mine = format!("Be brief.\n{RETIRED_LINE}");
        fs::write(&path, &mine).unwrap();
        assert_eq!(load_personality(folder.path(), None).unwrap(), mine.trim());
    }

    #[test]
    fn a_table_can_be_added_to_an_older_file() {
        let folder = tempfile::tempdir().unwrap();
        let old = "[server]\nlisten = \"127.0.0.1:0\"\n[model]\nkind = \"scripted\"\n[context]\n";
        fs::write(HostConfig::path(folder.path()), old).unwrap();
        let config = HostConfig::load(folder.path()).unwrap();
        assert!(config.memory.is_empty() && config.tools.enabled);
        let memory: Table = toml::from_str("kind = \"off\"").unwrap();
        HostConfig::replace_table(folder.path(), "memory", &memory).unwrap();
        assert_eq!(HostConfig::load(folder.path()).unwrap().memory, memory);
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
