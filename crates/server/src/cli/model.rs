//! Choosing the chat model without the settings of the app.

use std::{io::Read, path::Path};

use loki_providers::{CodexState, codex_state, list_models};
use loki_server::{HostConfig, store_secret};
use toml::{Table, Value};

use crate::Outcome;

const OLLAMA: &str = "http://127.0.0.1:11434/v1";
const KEY_NAME: &str = "LOKI_MODEL_API_KEY";

#[derive(clap::Args)]
pub struct ModelOptions {
    /// The model to use. Lists the ones on offer when missing.
    name: Option<String>,
    /// An OpenAI compatible service, up to and including the version.
    #[arg(long, default_value = OLLAMA, conflicts_with = "codex")]
    url: String,
    /// The key of the service, read from standard input.
    #[arg(long, conflicts_with = "codex")]
    key: bool,
    /// Use the ChatGPT account that Codex is signed in with.
    #[arg(long)]
    codex: bool,
}

pub async fn choose(data_dir: &Path, options: ModelOptions) -> Outcome {
    let key = match options.key {
        true => Some(read_key()?),
        false => None,
    };
    let offered = match options.codex {
        true => codex_models().await?,
        false => list_models(&options.url, key.as_deref()).await?,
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
    if let Some(key) = &key {
        store_secret(data_dir, KEY_NAME, Some(key))?;
    }
    let table = table(
        &name,
        (!options.codex).then_some(&options.url),
        key.is_some(),
    );
    HostConfig::replace_table(data_dir, "model", &table)?;
    println!("Loki uses {name} from the next start.");
    Ok(())
}

fn table(name: &str, url: Option<&String>, has_key: bool) -> Table {
    let mut table = Table::new();
    let mut set = |field: &str, value: &str| table.insert(field.into(), Value::from(value));
    set(
        "kind",
        if url.is_some() {
            "openai_compatible"
        } else {
            "codex"
        },
    );
    set("model", name);
    if let Some(url) = url {
        set("base_url", url);
    }
    if has_key {
        set("api_key_env", KEY_NAME);
    }
    table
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

    #[test]
    fn what_is_written_can_be_built() {
        let context = "kind = \"recent_messages\"".parse().unwrap();
        for table in [
            table("m", Some(&OLLAMA.to_owned()), true),
            table("m", None, false),
        ] {
            let secret = |name: &str| (name == KEY_NAME).then(|| "key".to_owned());
            loki_providers::build_slots(&table, &context, &Table::new(), &secret).unwrap();
        }
    }
}
