use std::path::Path;
use std::sync::Arc;

use loki_core::slots::{
    ContextBuilder, Embedder, ModelError, ModelProvider, Onlooker, Speaker, TokenCounter,
    Transcriber,
};
use serde::de::DeserializeOwned;
use thiserror::Error;
use toml::Table;

use crate::{
    AnthropicCompatible, AnthropicConfig, AnthropicOnlooker, Backend, BuiltInEmbedder,
    BuiltInSpeaker, BuiltInSpeakerConfig, BuiltInTranscriber, BuiltInTranscriberConfig, Codex,
    CodexConfig, CodexHearingConfig, CodexOnlooker, CodexTranscriber, Eyes, HeuristicCounter,
    Lexical, LlamaCppSpeaker, LlamaCppSpeakerConfig, OpenAiCompatible, OpenAiConfig,
    OpenAiEmbedder, OpenAiEmbedderConfig, OpenAiOnlooker, OpenAiSpeaker, OpenAiSpeakerConfig,
    OpenAiTranscriber, OpenAiTranscriberConfig, RecentMessages, Scripted, ScriptedConfig,
};

/// The two dialects that services for chat models speak.
pub const OPENAI: &str = "openai_compatible";
pub const ANTHROPIC: &str = "anthropic_compatible";

/// For the settings screen: what a service offers before it is configured.
pub async fn list_models(
    kind: &str,
    base_url: &str,
    key: Option<&str>,
) -> Result<Vec<String>, ModelError> {
    if kind == ANTHROPIC {
        crate::anthropic::list_models(base_url, key).await
    } else {
        crate::openai::list_models(base_url, key).await
    }
}

#[derive(Debug, Error, PartialEq, Eq)]
#[error("[{slot}] {message}")]
pub struct SlotError {
    pub slot: &'static str,
    pub message: String,
}

pub struct Slots {
    pub model: Arc<dyn ModelProvider>,
    pub context: Arc<dyn ContextBuilder>,
    /// `None` when Loki should not remember anything.
    pub memory: Option<MemorySettings>,
}

pub struct MemorySettings {
    pub embedder: Arc<dyn Embedder>,
    /// How many memories a reply may use.
    pub limit: usize,
}

const DEFAULT_RECALLED: i64 = 6;
const MAX_RECALLED: i64 = 50;

/// Builds every slot from its config table. `secret` looks up an environment
/// variable, so tests and the desktop app can supply their own source.
pub fn build_slots(
    model: &Table,
    context: &Table,
    memory: &Table,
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
        memory: build_memory(memory, secret).map_err(|message| SlotError {
            slot: "memory",
            message,
        })?,
    })
}

/// Uses the chat model's service, with another of its models when one is named.
/// `None` when the chat model is not a real one.
pub fn build_onlooker(
    model: &Table,
    other_model: &str,
    personality: &str,
    secret: &dyn Fn(&str) -> Option<String>,
) -> Result<Option<Arc<dyn Onlooker>>, SlotError> {
    let build = || {
        let (kind, mut rest) = split_kind(model)?;
        if kind == "scripted" {
            return Ok(None);
        }
        if !other_model.is_empty() {
            rest.insert("model".into(), other_model.into());
        }
        if kind == "codex" {
            let onlooker = CodexOnlooker::new(build_codex(rest)?, personality);
            return Ok(Some(Arc::new(onlooker) as _));
        }
        if kind == ANTHROPIC {
            let (config, key) = anthropic(rest, secret)?;
            let onlooker = AnthropicOnlooker::new(config, key, personality)?;
            return Ok(Some(Arc::new(onlooker) as _));
        }
        let config: OpenAiConfig = parse(rest)?;
        let key = key_of(config.api_key_env.as_deref(), secret)?;
        let onlooker = OpenAiOnlooker::new(config, key, personality)?;
        Ok(Some(Arc::new(onlooker) as Arc<dyn Onlooker>))
    };
    build().map_err(|message| SlotError {
        slot: "model",
        message,
    })
}

/// The same service, for questions about single pictures.
pub fn build_eyes(
    model: &Table,
    secret: &dyn Fn(&str) -> Option<String>,
) -> Result<Option<Arc<dyn Eyes>>, SlotError> {
    let build = || {
        let (kind, rest) = split_kind(model)?;
        match kind.as_str() {
            "scripted" => Ok(None),
            "codex" => {
                let eyes = CodexOnlooker::new(build_codex(rest)?, "");
                Ok(Some(Arc::new(eyes) as Arc<dyn Eyes>))
            }
            ANTHROPIC => {
                let (config, key) = anthropic(rest, secret)?;
                Ok(Some(Arc::new(AnthropicOnlooker::new(config, key, "")?) as _))
            }
            _ => {
                let config: OpenAiConfig = parse(rest)?;
                let key = key_of(config.api_key_env.as_deref(), secret)?;
                Ok(Some(Arc::new(OpenAiOnlooker::new(config, key, "")?) as _))
            }
        }
    };
    build().map_err(|message| SlotError {
        slot: "model",
        message,
    })
}

/// Something the model does apart from conversations.
#[derive(Debug, Clone, Copy)]
pub struct SideJob<'a> {
    /// The table it is set up in.
    pub slot: &'static str,
    /// Another model of the same service, or empty.
    pub model: &'a str,
    pub max_output_tokens: u32,
}

/// The chat model's service, answering as evenly as it can. `None` when the
/// chat model is not a real one.
pub fn build_side_model(
    model: &Table,
    job: SideJob,
    secret: &dyn Fn(&str) -> Option<String>,
) -> Result<Option<Arc<dyn ModelProvider>>, SlotError> {
    let build = || {
        let (kind, mut rest) = split_kind(model)?;
        if kind == "scripted" {
            return Ok(None);
        }
        if !job.model.trim().is_empty() {
            rest.insert("model".into(), job.model.trim().into());
        }
        if kind == "codex" {
            return Ok(Some(Arc::new(build_codex(rest)?) as _));
        }
        if kind == ANTHROPIC {
            // It thinks within the same limit, and newer models take no
            // temperature.
            let (mut config, key) = anthropic(rest, secret)?;
            config.max_output_tokens = job
                .max_output_tokens
                .max(crate::anthropic::default_output())
                .min(config.context_tokens / 2);
            return Ok(Some(Arc::new(AnthropicCompatible::new(config, key)?) as _));
        }
        rest.insert("temperature".into(), 0.0.into());
        rest.insert(
            "max_output_tokens".into(),
            i64::from(job.max_output_tokens).into(),
        );
        let mut config: OpenAiConfig = parse(rest)?;
        // Whatever model it is, the question needs room too.
        config.max_output_tokens = config.max_output_tokens.min(config.context_tokens / 2);
        let key = key_of(config.api_key_env.as_deref(), secret)?;
        Ok(Some(Arc::new(OpenAiCompatible::new(config, key)?) as _))
    };
    build().map_err(|message| SlotError {
        slot: job.slot,
        message,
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
            let key = key_of(config.api_key_env.as_deref(), secret)?;
            Ok(Arc::new(OpenAiCompatible::new(config, key)?))
        }
        ANTHROPIC => {
            let (config, key) = anthropic(rest, secret)?;
            Ok(Arc::new(AnthropicCompatible::new(config, key)?))
        }
        "codex" => Ok(Arc::new(build_codex(rest)?)),
        "scripted" => {
            let config: ScriptedConfig = parse(rest)?;
            Ok(Arc::new(Scripted::new(config)?))
        }
        other => Err(format!(
            "kind: unknown \"{other}\", expected openai_compatible, anthropic_compatible, codex or \
             scripted"
        )),
    }
}

fn anthropic(
    table: Table,
    secret: &dyn Fn(&str) -> Option<String>,
) -> Result<(AnthropicConfig, Option<String>), String> {
    let config: AnthropicConfig = parse(table)?;
    let key = key_of(config.api_key_env.as_deref(), secret)?;
    Ok((config, key))
}

fn build_codex(table: Table) -> Result<Codex, String> {
    let config: CodexConfig = parse(table)?;
    let backend = Backend::new(&config.program)?;
    Codex::new(config, backend)
}

pub(crate) fn key_of(
    name: Option<&str>,
    secret: &dyn Fn(&str) -> Option<String>,
) -> Result<Option<String>, String> {
    name.map(|name| secret(name).ok_or_else(|| format!("api_key_env: {name} is not set")))
        .transpose()
}

/// An empty table means the default, so older config files keep working.
fn build_memory(
    table: &Table,
    secret: &dyn Fn(&str) -> Option<String>,
) -> Result<Option<MemorySettings>, String> {
    let (kind, mut rest) = if table.contains_key("kind") {
        split_kind(table)?
    } else {
        ("lexical".to_owned(), table.clone())
    };
    let limit = match rest.remove("recall") {
        Some(value) => value
            .as_integer()
            .filter(|limit| (1..=MAX_RECALLED).contains(limit))
            .ok_or_else(|| format!("recall: must be a number from 1 to {MAX_RECALLED}"))?,
        None => DEFAULT_RECALLED,
    };
    let embedder: Arc<dyn Embedder> = match kind.as_str() {
        "openai_compatible" => {
            let config: OpenAiEmbedderConfig = parse(rest)?;
            let key = key_of(config.api_key_env.as_deref(), secret)?;
            Arc::new(OpenAiEmbedder::new(config, key)?)
        }
        "built_in" => Arc::new(BuiltInEmbedder::new(parse(rest)?)?),
        "lexical" | "off" => {
            if let Some(field) = rest.keys().next() {
                return Err(format!("{field}: unknown field"));
            }
            if kind == "off" {
                return Ok(None);
            }
            Arc::new(Lexical)
        }
        other => {
            return Err(format!(
                "kind: unknown \"{other}\", expected built_in, lexical, openai_compatible or off"
            ));
        }
    };
    Ok(Some(MemorySettings {
        embedder,
        limit: limit as usize,
    }))
}

/// What a voice needs besides its table.
pub struct VoiceSetting<'a> {
    /// How the character sounds, if it says so itself.
    pub character: Option<&'a str>,
    /// Voices that were made are kept here.
    pub data_dir: &'a Path,
    pub secret: &'a dyn Fn(&str) -> Option<String>,
}

/// No table means no voice.
pub fn build_voice(
    table: &Table,
    setting: &VoiceSetting,
) -> Result<Option<Arc<dyn Speaker>>, SlotError> {
    let build = || {
        if table.is_empty() {
            return Ok(None);
        }
        let (kind, rest) = split_kind(table)?;
        match kind.as_str() {
            "off" => Ok(None),
            "built_in" => {
                let config: BuiltInSpeakerConfig = parse(rest)?;
                let speaker = BuiltInSpeaker::new(config, setting.character, setting.data_dir)?;
                Ok(Some(Arc::new(speaker) as _))
            }
            "llama_cpp" => {
                let config: LlamaCppSpeakerConfig = parse(rest)?;
                let speaker =
                    LlamaCppSpeaker::new(config, None, setting.character, setting.data_dir)?;
                Ok(Some(Arc::new(speaker) as _))
            }
            "openai_compatible" => {
                let config: OpenAiSpeakerConfig = parse(rest)?;
                let key = key_of(config.api_key_env.as_deref(), setting.secret)?;
                Ok(Some(Arc::new(OpenAiSpeaker::new(config, key)?) as _))
            }
            other => Err(format!(
                "kind: unknown \"{other}\", expected built_in, llama_cpp, openai_compatible or off"
            )),
        }
    };
    build().map_err(|message| SlotError {
        slot: "voice",
        message,
    })
}

/// No table means the microphone stays off.
pub fn build_hearing(
    table: &Table,
    secret: &dyn Fn(&str) -> Option<String>,
) -> Result<Option<Arc<dyn Transcriber>>, SlotError> {
    let build = || {
        if table.is_empty() {
            return Ok(None);
        }
        let (kind, rest) = split_kind(table)?;
        match kind.as_str() {
            "off" => Ok(None),
            "openai_compatible" => {
                let config: OpenAiTranscriberConfig = parse(rest)?;
                let key = key_of(config.api_key_env.as_deref(), secret)?;
                Ok(Some(Arc::new(OpenAiTranscriber::new(config, key)?) as _))
            }
            "built_in" => {
                let config: BuiltInTranscriberConfig = parse(rest)?;
                Ok(Some(Arc::new(BuiltInTranscriber::new(config)?) as _))
            }
            "codex" => {
                let config: CodexHearingConfig = parse(rest)?;
                let backend = Backend::new(&config.program)?;
                Ok(Some(Arc::new(CodexTranscriber::new(backend)?) as _))
            }
            other => Err(format!(
                "kind: unknown \"{other}\", expected built_in, openai_compatible, codex or off"
            )),
        }
    };
    build().map_err(|message| SlotError {
        slot: "hearing",
        message,
    })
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

pub(crate) fn split_kind(table: &Table) -> Result<(String, Table), String> {
    let mut rest = table.clone();
    let kind = rest.remove("kind").ok_or("kind: missing")?;
    let kind = kind.as_str().ok_or("kind: must be text")?.to_owned();
    Ok((kind, rest))
}

pub(crate) fn parse<T: DeserializeOwned>(table: Table) -> Result<T, String> {
    table
        .try_into()
        .map_err(|error: toml::de::Error| error.message().to_owned())
}
