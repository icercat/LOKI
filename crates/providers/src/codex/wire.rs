//! What goes to the service and what comes back: the Responses API, as far as
//! a conversation needs it.

use loki_core::slots::{
    FinishReason, ModelError, ModelEvent, ModelMessage, ModelRequest, Role, ToolCall, ToolSpec,
};
use loki_protocol::Usage;
use serde::Deserialize;
use serde_json::{Value, json};

use super::CodexConfig;
use crate::events::{Dialect, Out};

pub fn empty_body(config: &CodexConfig, instructions: &str) -> Value {
    json!({
        "model": config.model,
        "instructions": instructions,
        "input": [],
        "store": false,
        "stream": true,
        "reasoning": { "effort": config.reasoning_effort, "summary": "auto" },
    })
}

fn said(role: &str, kind: &str, text: &str) -> Value {
    json!({ "type": "message", "role": role, "content": [{ "type": kind, "text": text }] })
}

/// One message may be several items: words, and each tool that was asked for.
fn items(message: &ModelMessage) -> Vec<Value> {
    match message.role {
        Role::System => vec![said("developer", "input_text", &message.content)],
        Role::User => vec![said("user", "input_text", &message.content)],
        Role::Tool => vec![json!({
            "type": "function_call_output",
            "call_id": message.tool_call_id,
            "output": message.content,
        })],
        Role::Assistant => {
            let words = (!message.content.is_empty())
                .then(|| said("assistant", "output_text", &message.content));
            let calls = message.tool_calls.iter().map(|call| {
                let is_json = serde_json::from_str::<Value>(&call.arguments).is_ok();
                json!({
                    "type": "function_call",
                    "call_id": call.id,
                    "name": call.name,
                    "arguments": if is_json { &call.arguments } else { "{}" },
                })
            });
            words.into_iter().chain(calls).collect()
        }
    }
}

fn tool(spec: &ToolSpec) -> Value {
    json!({
        "type": "function",
        "name": spec.name,
        "description": spec.description,
        "parameters": spec.parameters,
        "strict": false,
    })
}

pub fn body(config: &CodexConfig, request: &ModelRequest) -> Value {
    // The first message says who Loki is, and has a place of its own.
    let (instructions, rest) = match request.messages.split_first() {
        Some((first, rest)) if first.role == Role::System => (first.content.as_str(), rest),
        _ => ("", request.messages.as_slice()),
    };
    let mut body = empty_body(config, instructions);
    body["input"] = rest.iter().flat_map(items).collect();
    if !request.tools.is_empty() {
        body["tools"] = request.tools.iter().map(tool).collect();
    }
    body
}

#[derive(Deserialize)]
pub struct ModelList {
    #[serde(default)]
    models: Vec<Listed>,
}

#[derive(Deserialize)]
struct Listed {
    slug: String,
    #[serde(default)]
    visibility: Option<String>,
}

impl ModelList {
    /// Hidden ones are for the program's own use.
    pub fn offered(self) -> Vec<String> {
        self.models
            .into_iter()
            .filter(|model| model.visibility.as_deref() != Some("hide"))
            .map(|model| model.slug)
            .collect()
    }
}

pub struct Answer;

fn usage_of(response: &Value) -> Option<Usage> {
    let count = |name: &str| u32::try_from(response["usage"][name].as_u64()?).ok();
    Some(Usage {
        prompt_tokens: count("input_tokens")?,
        output_tokens: count("output_tokens")?,
    })
}

fn failure(error: &Value) -> ModelError {
    match error["code"].as_str().unwrap_or_default() {
        "rate_limit_exceeded" | "usage_limit_reached" | "insufficient_quota" => {
            ModelError::RateLimited { retry_after: None }
        }
        code => ModelError::Interrupted {
            detail: error["message"].as_str().unwrap_or(code).to_owned(),
        },
    }
}

impl Dialect for Answer {
    fn accept(&mut self, data: &str, out: &mut Out) {
        let event: Value = match serde_json::from_str(data) {
            Ok(event) => event,
            Err(error) => {
                return out.fail(ModelError::InvalidResponse {
                    detail: format!("unreadable event: {error}"),
                });
            }
        };
        let text = |name: &str| event[name].as_str().unwrap_or_default().to_owned();
        match event["type"].as_str().unwrap_or_default() {
            "response.output_text.delta" => {
                out.started = true;
                out.push(ModelEvent::TextDelta(text("delta")));
            }
            "response.reasoning_summary_text.delta" => {
                out.started = true;
                out.push(ModelEvent::ReasoningDelta(text("delta")));
            }
            // Each part of the summary starts with a heading.
            "response.reasoning_summary_part.added" if event["summary_index"] != 0 => {
                out.push(ModelEvent::ReasoningDelta("\n\n".into()));
            }
            "response.output_item.done" if event["item"]["type"] == "function_call" => {
                let part = |name: &str| event["item"][name].as_str().unwrap_or_default().to_owned();
                out.started = true;
                out.push(ModelEvent::ToolCall(ToolCall {
                    id: part("call_id"),
                    name: part("name"),
                    arguments: part("arguments"),
                }));
            }
            "response.completed" => out.push(ModelEvent::Completed {
                finish: FinishReason::Stop,
                usage: usage_of(&event["response"]),
            }),
            "response.incomplete" => {
                let reason = event["response"]["incomplete_details"]["reason"].as_str();
                out.push(ModelEvent::Completed {
                    finish: match reason {
                        Some("max_output_tokens") => FinishReason::Length,
                        other => FinishReason::Other(other.unwrap_or("incomplete").to_owned()),
                    },
                    usage: usage_of(&event["response"]),
                });
            }
            "response.failed" => out.fail(failure(&event["response"]["error"])),
            "error" => out.fail(failure(if event["error"].is_object() {
                &event["error"]
            } else {
                &event
            })),
            _ => {}
        }
    }

    fn end(&mut self, out: &mut Out) {
        out.cut_short();
    }
}
