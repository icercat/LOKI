use std::sync::Arc;

use loki_core::slots::{ContextBuilder, ModelProvider, TokenCounter};
use serde::de::DeserializeOwned;
use thiserror::Error;
use toml::Table;

use crate::{
    HeuristicCounter, OpenAiCompatible, OpenAiConfig, RecentMessages, Scripted, ScriptedConfig,
};

#[derive(Debug, Error, PartialEq, Eq)]
#[error("[{slot}] {message}")]
pub struct SlotError {
    pub slot: &'static str,
    pub message: String,
}

pub struct Slots {
    pub model: Arc<dyn ModelProvider>,
    pub context: Arc<dyn ContextBuilder>,
}

/// Builds every slot from its config table. `secret` looks up an environment
/// variable, so tests and the desktop app can supply their own source.
pub fn build_slots(
    model: &Table,
    context: &Table,
    secret: &dyn Fn(&str) -> Option<String>,
) -> Result<Slots, SlotError> {
    Ok(Slots {
        model: build_model(model, secret).map_err(|message| SlotError {
            slot: "model",
            message,
        })?,
        context: build_context(context).map_err(|message| SlotError {
            slot: "context",
            message,
        })?,
    })
}

fn build_model(
    table: &Table,
    secret: &dyn Fn(&str) -> Option<String>,
) -> Result<Arc<dyn ModelProvider>, String> {
    let (kind, rest) = split_kind(table)?;
    match kind.as_str() {
        "openai_compatible" => {
            let config: OpenAiConfig = parse(rest)?;
            let key = match &config.api_key_env {
                Some(name) => {
                    Some(secret(name).ok_or_else(|| format!("api_key_env: {name} is not set"))?)
                }
                None => None,
            };
            Ok(Arc::new(OpenAiCompatible::new(config, key)?))
        }
        "scripted" => {
            let config: ScriptedConfig = parse(rest)?;
            Ok(Arc::new(Scripted::new(config)?))
        }
        other => Err(format!(
            "kind: unknown \"{other}\", expected openai_compatible or scripted"
        )),
    }
}

fn build_context(table: &Table) -> Result<Arc<dyn ContextBuilder>, String> {
    let (kind, mut rest) = split_kind(table)?;
    if kind != "recent_messages" {
        return Err(format!(
            "kind: unknown \"{kind}\", expected recent_messages"
        ));
    }
    let counter = match rest.remove("token_counter") {
        Some(value) => value
            .as_str()
            .ok_or("token_counter: must be text")?
            .to_owned(),
        None => "heuristic".to_owned(),
    };
    if let Some(field) = rest.keys().next() {
        return Err(format!("{field}: unknown field"));
    }
    Ok(Arc::new(RecentMessages::new(build_counter(&counter)?)))
}

fn build_counter(kind: &str) -> Result<Box<dyn TokenCounter>, String> {
    match kind {
        "heuristic" => Ok(Box::new(HeuristicCounter)),
        other => Err(format!(
            "token_counter: unknown \"{other}\", expected heuristic"
        )),
    }
}

fn split_kind(table: &Table) -> Result<(String, Table), String> {
    let mut rest = table.clone();
    let kind = rest.remove("kind").ok_or("kind: missing")?;
    let kind = kind.as_str().ok_or("kind: must be text")?.to_owned();
    Ok((kind, rest))
}

fn parse<T: DeserializeOwned>(table: Table) -> Result<T, String> {
    table
        .try_into()
        .map_err(|error: toml::de::Error| error.message().to_owned())
}
