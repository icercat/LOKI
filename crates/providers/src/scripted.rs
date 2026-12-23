//! A pretend model. Answers from a script, on a schedule, and fails on cue.

use std::{collections::VecDeque, time::Duration};

use async_trait::async_trait;
use futures::{StreamExt, stream};
use loki_core::slots::{
    FinishReason, ModelDescriptor, ModelError, ModelEvent, ModelHealth, ModelProvider,
    ModelRequest, ModelStream, Role, TimeoutPhase, ToolCall, WireRequest,
};
use loki_protocol::Usage;
use serde::Deserialize;
use serde_json::json;

use crate::openai::{wire_message, wire_tool};

const DEFAULT_SCRIPT: &str = include_str!("default_script.toml");
const CHARS_PER_DELTA: usize = 2;

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScriptedConfig {
    /// Without a script the built-in one is used.
    #[serde(default)]
    pub script: Option<std::path::PathBuf>,
    #[serde(default = "default_context")]
    pub context_tokens: u32,
    #[serde(default = "default_output")]
    pub max_output_tokens: u32,
}

fn default_context() -> u32 {
    32_768
}

fn default_output() -> u32 {
    2_048
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct Script {
    reply: Vec<Reply>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct Reply {
    /// Chosen when the new message contains this. Without it, always matches.
    #[serde(default, rename = "match")]
    matches: Option<String>,
    /// `{message}` is the new message, `{previous}` the user message before it.
    text: String,
    /// A tool to ask for first. Skipped when the tool is not on offer.
    #[serde(default)]
    tool: Option<ScriptedCall>,
    #[serde(default)]
    reasoning: String,
    #[serde(default = "default_first_token")]
    first_token_ms: u64,
    #[serde(default = "default_delta")]
    delta_ms: u64,
    #[serde(default)]
    fail: Option<Failure>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct ScriptedCall {
    name: String,
    #[serde(default)]
    arguments: toml::Table,
    /// What to say with the tool's answer in `{result}`.
    then: String,
}

fn default_first_token() -> u64 {
    320
}

fn default_delta() -> u64 {
    28
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Failure {
    Unreachable,
    Unauthorized,
    RateLimited,
    TimedOut,
    Rejected,
    InvalidResponse,
    Interrupted,
}

impl Failure {
    /// Failures that happen after the reply has started.
    fn is_midway(self) -> bool {
        matches!(self, Self::Interrupted | Self::InvalidResponse)
    }

    fn error(self) -> ModelError {
        match self {
            Self::Unreachable => ModelError::Unreachable {
                detail: "connection refused".into(),
            },
            Self::Unauthorized => ModelError::Unauthorized,
            Self::RateLimited => ModelError::RateLimited {
                retry_after: Some(Duration::from_secs(20)),
            },
            Self::TimedOut => ModelError::TimedOut {
                phase: TimeoutPhase::FirstToken,
            },
            Self::Rejected => ModelError::Rejected {
                status: 400,
                body: r#"{"error":{"message":"scripted rejection"}}"#.into(),
            },
            Self::InvalidResponse => ModelError::InvalidResponse {
                detail: "the stream contained something that is not JSON".into(),
            },
            Self::Interrupted => ModelError::Interrupted {
                detail: "connection closed mid-reply".into(),
            },
        }
    }
}

pub struct Scripted {
    config: ScriptedConfig,
    script: Script,
}

impl Scripted {
    pub fn new(config: ScriptedConfig) -> Result<Self, String> {
        let source = match &config.script {
            Some(path) => std::fs::read_to_string(path)
                .map_err(|error| format!("script {}: {error}", path.display()))?,
            None => DEFAULT_SCRIPT.to_owned(),
        };
        Self::from_script(config, &source)
    }

    pub fn from_script(config: ScriptedConfig, source: &str) -> Result<Self, String> {
        let script: Script = toml::from_str(source).map_err(|error| format!("script: {error}"))?;
        if !script.reply.iter().any(|reply| reply.matches.is_none()) {
            return Err("script: one reply without `match` is needed as the default".into());
        }
        Ok(Self { config, script })
    }

    fn pick(&self, message: &str) -> &Reply {
        let replies = &self.script.reply;
        replies
            .iter()
            .find(|reply| {
                reply
                    .matches
                    .as_deref()
                    .is_some_and(|m| message.contains(m))
            })
            .or_else(|| replies.iter().find(|reply| reply.matches.is_none()))
            .expect("checked when the script was loaded")
    }
}

fn pieces(text: &str) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    chars
        .chunks(CHARS_PER_DELTA)
        .map(|chunk| chunk.iter().collect())
        .collect()
}

#[async_trait]
impl ModelProvider for Scripted {
    fn descriptor(&self) -> ModelDescriptor {
        ModelDescriptor {
            kind: "scripted".into(),
            model: "scripted".into(),
            context_tokens: self.config.context_tokens,
            max_output_tokens: self.config.max_output_tokens,
        }
    }

    async fn health(&self) -> Result<ModelHealth, ModelError> {
        Ok(ModelHealth {
            model_available: Some(true),
        })
    }

    fn wire_request(&self, request: &ModelRequest) -> WireRequest {
        let messages: Vec<_> = request.messages.iter().map(wire_message).collect();
        let mut body = json!({ "model": "scripted", "messages": messages });
        if !request.tools.is_empty() {
            body["tools"] = request.tools.iter().map(wire_tool).collect();
        }
        WireRequest {
            endpoint: "scripted".into(),
            body,
        }
    }

    async fn stream_chat(&self, request: ModelRequest) -> Result<ModelStream, ModelError> {
        let mut said = request
            .messages
            .iter()
            .rev()
            .filter(|message| message.role == Role::User)
            .map(|message| message.content.as_str());
        let message = said.next().unwrap_or_default();
        let previous = said.next().unwrap_or("…");
        let reply = self.pick(message).clone();
        let result = request
            .messages
            .last()
            .filter(|message| message.role == Role::Tool)
            .map(|message| message.content.as_str());
        let offered = reply
            .tool
            .as_ref()
            .filter(|call| request.tools.iter().any(|tool| tool.name == call.name));
        let (template, call) = match (result, &reply.tool, offered) {
            (Some(result), Some(call), _) => (call.then.replace("{result}", result), None),
            (None, _, Some(call)) => (String::new(), Some(call)),
            _ => (reply.text.clone(), None),
        };
        let text = template
            .replace("{previous}", previous)
            .replace("{message}", message);

        let first_wait = Duration::from_millis(reply.first_token_ms);
        if let Some(failure) = reply.fail.filter(|failure| !failure.is_midway()) {
            tokio::time::sleep(first_wait).await;
            return Err(failure.error());
        }

        let prompt_chars: usize = request
            .messages
            .iter()
            .map(|m| m.content.chars().count())
            .sum();
        let last = match reply.fail {
            Some(failure) => Err(failure.error()),
            None => Ok(ModelEvent::Completed {
                finish: FinishReason::Stop,
                usage: Some(Usage {
                    prompt_tokens: prompt_chars as u32,
                    output_tokens: text.chars().count() as u32,
                }),
            }),
        };
        let call = call.map(|call| {
            // Text arguments may quote the message, like the reply does.
            let arguments = json!(call.arguments).to_string();
            let quoted = json!(message).to_string();
            Ok(ModelEvent::ToolCall(ToolCall {
                id: format!("call_{}", request.messages.len()),
                name: call.name.clone(),
                arguments: arguments.replace("{message}", quoted.trim_matches('"')),
            }))
        });
        let events: VecDeque<_> = pieces(&reply.reasoning)
            .into_iter()
            .map(|piece| Ok(ModelEvent::ReasoningDelta(piece)))
            .chain(
                pieces(&text)
                    .into_iter()
                    .map(|piece| Ok(ModelEvent::TextDelta(piece))),
            )
            .chain(call)
            .chain(std::iter::once(last))
            .collect();

        let pause = Duration::from_millis(reply.delta_ms);
        let waits = std::iter::once(first_wait).chain(std::iter::repeat(pause));
        Ok(stream::iter(events.into_iter().zip(waits))
            .then(|(event, wait)| async move {
                tokio::time::sleep(wait).await;
                event
            })
            .boxed())
    }
}
