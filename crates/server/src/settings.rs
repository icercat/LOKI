//! Changing the config file from outside the app. A change is tried out in
//! memory first, so that a slip never costs anybody a host that works.

use std::{collections::HashMap, path::Path, sync::Arc};

use loki_providers::{
    AvatarStage, SlotError, VoiceSetting, Workshop, build_eyes, build_hearing, build_pictures,
    build_search, build_slots, build_tools, build_voice,
};
use thiserror::Error;
use toml::{Table, Value};
use toml_edit::{Item, TableLike, Value as Written};

use crate::{
    config::{
        ConfigError, HostConfig, SECRETS_FILE, current_text, document, load_secrets, secret_from,
        store_secret, with_table, write_whole,
    },
    guard::build_guard,
    host::check_dream,
};

#[derive(Debug, Error)]
pub enum SettingError {
    #[error(transparent)]
    Config(#[from] ConfigError),
    #[error(transparent)]
    Slot(#[from] SlotError),
    #[error("{0}: there is no such setting")]
    Unknown(String),
    #[error("{0}: expected a table such as \"{{ kind = 'off' }}\"")]
    NotATable(String),
    /// Never says what the key was.
    #[error(
        "{setting}: keys do not belong in config.toml. Put a line {name}=... into {file} and set \
         {table}.{field} to {name}"
    )]
    Key {
        setting: String,
        table: String,
        field: &'static str,
        name: &'static str,
        file: String,
    },
}

type Secret<'a> = &'a dyn Fn(&str) -> Option<String>;

fn kind(kind: &str) -> Table {
    Table::from_iter([("kind".to_owned(), kind.into())])
}

/// Every part that a host could not be built with, short of the database and
/// the port. Each part is tried on its own, so one does not hide another.
fn problems(config: &HostConfig, data_dir: &Path, secret: Secret) -> Vec<SlotError> {
    let (no_model, no_memory) = (kind("scripted"), kind("off"));
    let voice = VoiceSetting {
        character: None,
        data_dir,
        secret,
    };
    [
        build_slots(&config.model, &config.context, &no_memory, secret).err(),
        build_slots(&no_model, &config.context, &config.memory, secret)
            .err()
            .filter(|error| error.slot == "memory"),
        build_voice(&config.voice, &voice).err(),
        build_hearing(&config.hearing, secret).err(),
        build_search(&config.search, secret).err(),
        check_tools(config, data_dir, secret).err(),
        build_guard(config, data_dir, secret).err(),
        check_dream(config, secret).err(),
    ]
    .into_iter()
    .flatten()
    .collect()
}

fn check_tools(config: &HostConfig, data_dir: &Path, secret: Secret) -> Result<(), SlotError> {
    let workshop = Workshop {
        memories: None,
        stage: &Arc::<AvatarStage>::default(),
        commands: &config.commands,
        data_dir,
        inbox: data_dir,
        searcher: None,
        // A model that does not work is a problem of its own.
        eyes: build_eyes(&config.model, secret).unwrap_or_default(),
        screens: &Arc::default(),
        key_names: &[],
    };
    let failed = |message| SlotError {
        slot: "tools",
        message,
    };
    build_tools(&config.tools, &workshop).map_err(failed)?;
    build_pictures(&config.tools).map_err(failed)?;
    Ok(())
}

/// Whether a host could start with what the files say now.
pub fn check_settings(data_dir: &Path) -> Result<(), SettingError> {
    let config = HostConfig::load(data_dir)?;
    let secrets = load_secrets(data_dir)?;
    let secret = |name: &str| secret_from(&secrets, name);
    match problems(&config, data_dir, &secret).into_iter().next() {
        Some(problem) => Err(problem.into()),
        None => Ok(()),
    }
}

/// Writes a new config file, unless it would break something. What was broken
/// before does not count, or nobody could mend one part after the other.
fn adopt(data_dir: &Path, text: &str, key: Option<(&str, &str)>) -> Result<(), SettingError> {
    let path = HostConfig::path(data_dir);
    let secrets = load_secrets(data_dir)?;
    let before = HostConfig::parse(&path, &current_text(data_dir)?)
        .map(|config| problems(&config, data_dir, &|name| secret_from(&secrets, name)))
        .unwrap_or_default();

    let after = HostConfig::parse(&path, text)?;
    let problem = problems(&after, data_dir, &|name| known(&secrets, key, name))
        .into_iter()
        .find(|problem| !before.contains(problem));
    if let Some(problem) = problem {
        return Err(problem.into());
    }
    if let Some((name, key)) = key {
        store_secret(data_dir, name, Some(key))?;
    }
    // A file that stays the same gives nobody a reason to restart.
    if !path.exists() || current_text(data_dir)? != text {
        write_whole(&path, text, false)?;
    }
    Ok(())
}

/// Like [`secret_from`], with a key that is not in the file yet.
fn known(
    secrets: &HashMap<String, String>,
    key: Option<(&str, &str)>,
    name: &str,
) -> Option<String> {
    let new = key.filter(|(new, _)| *new == name);
    new.map(|(_, key)| key.to_owned())
        .or_else(|| secret_from(secrets, name))
}

/// Replaces one table, together with the key it names if that is a new one.
pub fn change_table(
    data_dir: &Path,
    name: &str,
    table: &Table,
    key: Option<(&str, &str)>,
) -> Result<(), SettingError> {
    let path = HostConfig::path(data_dir);
    let text = with_table(&path, &current_text(data_dir)?, name, table)?;
    adopt(data_dir, &text, key)
}

/// One setting such as `voice.kind`, one table, or everything.
pub fn get_setting(data_dir: &Path, setting: Option<&str>) -> Result<String, SettingError> {
    let config = HostConfig::look(data_dir)?;
    let unknown = || SettingError::Unknown(setting.unwrap_or_default().to_owned());
    let whole = Table::try_from(config).map_err(|_| unknown())?;
    let mut value = Value::Table(whole);
    for name in setting.into_iter().flat_map(|setting| setting.split('.')) {
        value = value.get(name).cloned().ok_or_else(unknown)?;
    }
    Ok(match value {
        Value::String(text) => text,
        Value::Table(table) => toml::to_string(&table).map_err(|_| unknown())?,
        other => other.to_string(),
    })
}

/// Sets one setting, or a whole table when `setting` has no dot. The value is
/// read as TOML if that works out, and as plain text otherwise.
pub fn set_setting(data_dir: &Path, setting: &str, value: &str) -> Result<(), SettingError> {
    let names: Vec<&str> = setting.split('.').collect();
    if names.iter().any(|name| name.trim().is_empty()) {
        return Err(SettingError::Unknown(setting.to_owned()));
    }
    let readings: Vec<Written> = as_toml(value)
        .into_iter()
        .chain([Written::from(value)])
        .collect();
    for reading in &readings {
        refuse_keys(data_dir, setting, reading)?;
    }
    let mut first_problem = None;
    for reading in readings {
        match set(data_dir, &names, reading) {
            Ok(()) => return Ok(()),
            Err(problem) => first_problem = first_problem.or(Some(problem)),
        }
    }
    Err(first_problem.unwrap_or_else(|| SettingError::Unknown(setting.to_owned())))
}

fn as_toml(value: &str) -> Option<Written> {
    let document: toml_edit::DocumentMut = format!("value = {value}").parse().ok()?;
    let is_alone = document.len() == 1;
    let mut value = document.get("value")?.as_value()?.clone();
    value.decor_mut().clear();
    is_alone.then_some(value)
}

fn set(data_dir: &Path, names: &[&str], value: Written) -> Result<(), SettingError> {
    let setting = || names.join(".");
    let Some((last, parents)) = names
        .split_last()
        .filter(|(_, parents)| !parents.is_empty())
    else {
        let table = value
            .as_inline_table()
            .and_then(|table| toml::from_str(&table.clone().into_table().to_string()).ok())
            .ok_or_else(|| SettingError::NotATable(setting()))?;
        return change_table(data_dir, names[0], &table, None);
    };
    let path = HostConfig::path(data_dir);
    let mut document = document(&path, &current_text(data_dir)?)?;
    let mut place: &mut dyn TableLike = document.as_table_mut();
    for name in parents {
        place = place
            .entry(name)
            .or_insert_with(toml_edit::table)
            .as_table_like_mut()
            .ok_or_else(|| SettingError::Unknown(setting()))?;
    }
    if let Some(current) = place.get_mut(last).and_then(Item::as_value_mut) {
        // Comments after a value belong to it.
        let decor = current.decor().clone();
        *current = value;
        *current.decor_mut() = decor;
    } else {
        place.insert(last, Item::Value(value));
    }
    adopt(data_dir, &document.to_string(), None)
}

/// The variable a table looks for its key in, unless told otherwise.
fn key_name(table: &str) -> &'static str {
    match table {
        "memory" => "LOKI_MEMORY_API_KEY",
        "voice" => "LOKI_VOICE_API_KEY",
        "hearing" => "LOKI_HEARING_API_KEY",
        "search" => "LOKI_SEARCH_API_KEY",
        "storage" => "LOKI_DATABASE_URL",
        _ => "LOKI_MODEL_API_KEY",
    }
}

fn is_variable_name(name: &str) -> bool {
    name.starts_with(|letter: char| letter.is_ascii_alphabetic() || letter == '_')
        && name
            .chars()
            .all(|letter| letter.is_ascii_alphanumeric() || letter == '_')
        && name == name.to_uppercase()
}

/// An address such as `postgres://name:password@computer/`.
fn has_password(text: &str) -> bool {
    text.split_once("://").is_some_and(|(_, rest)| {
        let computer = rest.split(['/', '?', '#']).next().unwrap_or_default();
        computer.contains('@')
    })
}

fn is_key(name: &str, value: &Written) -> bool {
    let name = name.to_lowercase();
    let text = value.as_str();
    if name.ends_with("_env") {
        return text.is_some_and(|text| !is_variable_name(text));
    }
    let is_named_so = ["api_key", "apikey", "password", "secret", "authorization"]
        .iter()
        .any(|word| name.contains(word));
    is_named_so || matches!(&*name, "key" | "token") || text.is_some_and(has_password)
}

/// The config file is read by more eyes than the file for keys.
fn refuse_keys(data_dir: &Path, setting: &str, value: &Written) -> Result<(), SettingError> {
    let last = setting.rsplit('.').next().unwrap_or(setting);
    if is_key(last, value) {
        let table = setting.split('.').next().unwrap_or(setting);
        return Err(SettingError::Key {
            setting: setting.to_owned(),
            table: table.to_owned(),
            field: match table {
                "storage" => "url_env",
                _ => "api_key_env",
            },
            name: key_name(table),
            file: data_dir.join(SECRETS_FILE).display().to_string(),
        });
    }
    for (name, value) in value.as_inline_table().into_iter().flatten() {
        refuse_keys(data_dir, &format!("{setting}.{name}"), value)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    fn text(folder: &Path) -> String {
        fs::read_to_string(HostConfig::path(folder)).unwrap_or_default()
    }

    #[test]
    fn a_setting_changes_and_the_comments_stay() {
        let folder = tempfile::tempdir().unwrap();
        let folder = folder.path();
        assert_eq!(get_setting(folder, Some("memory.recall")).unwrap(), "6");
        assert!(text(folder).is_empty(), "looking writes nothing");

        set_setting(folder, "memory.recall", "8").unwrap();
        assert_eq!(get_setting(folder, Some("memory.recall")).unwrap(), "8");
        let written = text(folder);
        let line = written
            .lines()
            .find(|line| line.starts_with("recall"))
            .unwrap();
        assert!(line.contains("# 每次最多帶入幾則"), "{line}");
        assert!(written.contains("# Loki 的設定"));

        set_setting(folder, "server.listen", "0.0.0.0:25654").unwrap();
        set_setting(folder, "tools.folders", r#"["/notes", 'D:\notes']"#).unwrap();
        set_setting(folder, "tools.write", "true").unwrap();
        let config = HostConfig::load(folder).unwrap();
        assert!(config.server.listen.ip().is_unspecified() && config.tools.write);
        assert_eq!(config.tools.folders.len(), 2);
    }

    #[test]
    fn what_cannot_be_built_is_not_written() {
        let folder = tempfile::tempdir().unwrap();
        let folder = folder.path();
        set_setting(folder, "memory.recall", "8").unwrap();
        let before = text(folder);
        for (setting, value) in [
            ("memory.kind", "magic"),
            ("memory.recall", "1000"),
            ("memory.nonsense", "1"),
            ("search.kind", "searxng"),
            ("tools.write", "perhaps"),
            ("server.listen", "everywhere"),
            ("nonsense.kind", "1"),
            ("server", "off"),
            ("memory.", "1"),
            ("model.api_key_env", "LOKI_TEST_UNSET"),
        ] {
            assert!(set_setting(folder, setting, value).is_err(), "{setting}");
            assert_eq!(text(folder), before, "{setting}");
        }
    }

    #[test]
    fn a_table_is_replaced_at_once() {
        let folder = tempfile::tempdir().unwrap();
        let folder = folder.path();
        let searxng = "{ kind = 'searxng', base_url = 'http://127.0.0.1:8080' }";
        set_setting(folder, "search", searxng).unwrap();
        assert_eq!(get_setting(folder, Some("search.kind")).unwrap(), "searxng");
        assert!(
            get_setting(folder, Some("search"))
                .unwrap()
                .contains("8080")
        );
        assert!(get_setting(folder, None).unwrap().contains("[search]"));
        // A model that is a number to TOML is still a name.
        let model = "{ kind = 'openai_compatible', base_url = 'http://x/v1', model = 'm' }";
        set_setting(folder, "model", model).unwrap();
        set_setting(folder, "model.model", "5").unwrap();
        assert_eq!(get_setting(folder, Some("model.model")).unwrap(), "5");
    }

    #[test]
    fn keys_are_refused_and_never_repeated() {
        let folder = tempfile::tempdir().unwrap();
        let folder = folder.path();
        for (setting, value) in [
            ("model.api_key", "sk-hidden"),
            ("model.api_key_env", "sk-hidden"),
            ("voice", "{ kind = 'off', api_key = 'sk-hidden' }"),
            ("voice.extra", "{ token = 'sk-hidden' }"),
            ("storage.url", "postgres://me:sk-hidden@x/db"),
            ("model.base_url", "https://sk-hidden@x/v1"),
        ] {
            let error = set_setting(folder, setting, value).unwrap_err();
            assert!(matches!(error, SettingError::Key { .. }), "{error}");
            let error = error.to_string();
            assert!(!error.contains("sk-hidden"), "{error}");
            assert!(error.contains(".env"), "{error}");
        }
        assert!(text(folder).is_empty());
    }

    #[test]
    fn a_new_key_comes_with_its_table_or_not_at_all() {
        let folder = tempfile::tempdir().unwrap();
        let folder = folder.path();
        let table = |kind: &str| {
            let text = format!("kind = \"{kind}\"\napi_key_env = \"LOKI_TEST_BRAVE\"");
            toml::from_str::<Table>(&text).unwrap()
        };
        let key = Some(("LOKI_TEST_BRAVE", "one"));
        assert!(change_table(folder, "search", &table("bing"), key).is_err());
        assert!(load_secrets(folder).unwrap().is_empty());
        change_table(folder, "search", &table("brave"), key).unwrap();
        assert_eq!(load_secrets(folder).unwrap()["LOKI_TEST_BRAVE"], "one");
        assert!(check_settings(folder).is_ok());
    }

    #[test]
    fn one_broken_part_does_not_keep_another_from_being_mended() {
        let folder = tempfile::tempdir().unwrap();
        let folder = folder.path();
        set_setting(folder, "memory.recall", "8").unwrap();
        let broken = text(folder)
            .replace("kind = \"lexical\"", "kind = \"magic\"")
            .replace("kind = \"exa\"", "kind = \"bing\"");
        fs::write(HostConfig::path(folder), broken).unwrap();
        assert!(check_settings(folder).is_err());
        set_setting(folder, "search.kind", "exa").unwrap();
        assert!(set_setting(folder, "voice.kind", "magic").is_err());
        set_setting(folder, "memory.kind", "lexical").unwrap();
        assert!(check_settings(folder).is_ok());
    }
}
