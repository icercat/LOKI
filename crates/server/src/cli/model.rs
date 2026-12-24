//! Choosing the chat model without the settings of the app.

use std::{io::Read, path::Path};

use loki_providers::{CodexState, codex_state, list_models};
use loki_server::{HostConfig, SettingError, change_table, load_secrets, store_secret};
use toml::Table;

use crate::{
    Outcome,
    forms::{Key, Service, changed, same_address, text},
    remote,
};

pub const OLLAMA: &str = "http://127.0.0.1:11434/v1";
const KEY_NAME: &str = "LOKI_MODEL_API_KEY";
const SERVICE: &str = "openai_compatible";
const CODEX: &str = "codex";

#[derive(clap::Args)]
pub struct ModelOptions {
    /// The model to use. Lists the ones on offer when missing.
    name: Option<String>,
    /// An OpenAI compatible service, up to and including the version.
    #[arg(long, default_value = OLLAMA, conflicts_with = "codex")]
    url: String,
    /// The key of the service, read from standard input. The stored one is
    /// used when it is for the same address.
    #[arg(long, conflicts_with = "codex")]
    key: bool,
    /// Use the ChatGPT account that Codex is signed in with.
    #[arg(long)]
    codex: bool,
}

/// Where the chat model runs.
pub enum Source {
    Service {
        url: String,
        /// `None` goes on with the stored one, if it is for this address.
        key: Option<String>,
    },
    Codex,
}

pub async fn choose(data_dir: &Path, options: ModelOptions) -> Outcome {
    let key = match options.key {
        true => Some(read_key()?),
        false => None,
    };
    let source = match options.codex {
        true => Source::Codex,
        false => Source::Service {
            url: options.url,
            key,
        },
    };
    let offered = match &source {
        Source::Codex => codex_models().await?,
        Source::Service { url, key } => {
            let stored = stored_key(data_dir, url)?;
            let key = key.as_ref().or(stored.as_ref());
            list_models(url, key.map(String::as_str)).await?
        }
    };
    let Some(name) = options.name else {
        for model in offered {
            println!("{model}");
        }
        return Ok(());
    };
    if !offered.contains(&name) {
        return Err(format!(
            "the service has no model \"{name}\"; it has: {}",
            offered.join(", ")
        )
        .into());
    }
    adopt(data_dir, &name, &source)?;
    println!("Loki uses {name}. {}", remote::when_it_counts(data_dir));
    Ok(())
}

/// The key of the present service, if that is at this address.
pub fn stored_key(data_dir: &Path, url: &str) -> Result<Option<String>, SettingError> {
    let model = HostConfig::look(data_dir)?.model;
    let name = text(&model, "api_key_env");
    if name.is_empty() || !same_address(text(&model, "base_url"), url) {
        return Ok(None);
    }
    let stored = load_secrets(data_dir)?;
    Ok(std::env::var(name)
        .ok()
        .or_else(|| stored.get(name).cloned())
        .filter(|key| !key.is_empty()))
}

pub fn adopt(data_dir: &Path, name: &str, source: &Source) -> Result<(), SettingError> {
    let before = HostConfig::look(data_dir)?.model;
    let table = table(&before, name, source);
    let key = match source {
        Source::Service { key, .. } => key.as_deref().map(|key| (KEY_NAME, key)),
        Source::Codex => None,
    };
    change_table(data_dir, "model", &table, key)?;
    // Nothing says any more which address it was for.
    if text(&before, "api_key_env") == KEY_NAME && text(&table, "api_key_env") != KEY_NAME {
        store_secret(data_dir, KEY_NAME, None)?;
    }
    Ok(())
}

fn table(before: &Table, name: &str, source: &Source) -> Table {
    let service = match source {
        Source::Codex => Service {
            model: Some(name),
            ..Service::plain(CODEX)
        },
        Source::Service { url, key } => Service {
            kind: SERVICE,
            base_url: Some(url),
            model: Some(name),
            key: match key {
                Some(_) => Key::In(KEY_NAME),
                None => Key::AsBefore,
            },
        },
    };
    changed(before, &service, &[])
}

fn read_key() -> Result<String, Box<dyn std::error::Error>> {
    let mut key = String::new();
    std::io::stdin().read_to_string(&mut key)?;
    match key.trim() {
        "" => Err("no key on standard input".into()),
        key => Ok(key.to_owned()),
    }
}

async fn codex_models() -> Result<Vec<String>, String> {
    match codex_state("").await {
        CodexState::Ready { models } => Ok(models),
        CodexState::NoProgram => Err("Codex is not installed here".into()),
        CodexState::SignedOut => Err("sign in first with: codex login".into()),
        CodexState::Failed { detail } => Err(format!("Codex did not answer: {detail}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(url: &str, key: Option<&str>) -> Source {
        Source::Service {
            url: url.into(),
            key: key.map(str::to_owned),
        }
    }

    #[test]
    fn what_is_written_can_be_built() {
        let context = "kind = \"recent_messages\"".parse().unwrap();
        for source in [at(OLLAMA, Some("key")), at(OLLAMA, None), Source::Codex] {
            let table = table(&Table::new(), "m", &source);
            let secret = |name: &str| (name == KEY_NAME).then(|| "key".to_owned());
            loki_providers::build_slots(&table, &context, &Table::new(), &secret).unwrap();
        }
    }

    #[test]
    fn a_key_stays_with_its_address_and_goes_with_it() {
        let folder = tempfile::tempdir().unwrap();
        let folder = folder.path();
        let one = "https://one.example/v1";
        adopt(folder, "a", &at(one, Some("secret"))).unwrap();
        assert_eq!(stored_key(folder, one).unwrap().unwrap(), "secret");
        assert_eq!(stored_key(folder, OLLAMA).unwrap(), None);

        adopt(folder, "b", &at(one, None)).unwrap();
        assert!(stored_key(folder, one).unwrap().is_some());
        adopt(folder, "c", &at(OLLAMA, None)).unwrap();
        assert!(load_secrets(folder).unwrap().is_empty());
        let model = HostConfig::look(folder).unwrap().model;
        assert!(!model.contains_key("api_key_env"));
    }
}
