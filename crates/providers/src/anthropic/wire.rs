//! What is sent to the Messages API, and what comes back in pieces.

use loki_core::slots::{
    FinishReason, ModelError, ModelEvent, ModelMessage, ModelRequest, Role, ToolCall, ToolSpec,
};
use loki_protocol::Usage;
use serde::Deserialize;
use serde_json::{Map, Value, json};

use super::AnthropicConfig;
use crate::events::{Dialect, Out};

pub(super) fn has_thinking(request: &ModelRequest) -> bool {
    request
        .messages
        .iter()
        .any(|message| message.original.is_some())
}

pub(super) fn without_thinking(request: &ModelRequest) -> ModelRequest {
    let messages = request.messages.iter().map(|message| ModelMessage {
        original: None,
        ..message.clone()
    });
    ModelRequest {
        messages: messages.collect(),
        tools: request.tools.clone(),
    }
}

fn wire_tool(tool: &ToolSpec) -> Value {
    json!({
        "name": tool.name,
        "description": tool.description,
        "input_schema": tool.parameters,
    })
}

/// Only an object is taken, and the model may have written anything.
fn input(arguments: &str) -> Value {
    match serde_json::from_str(arguments) {
        Ok(Value::Object(fields)) => Value::Object(fields),
        _ => json!({}),
    }
}

fn text(text: &str) -> Option<Value> {
    // An empty one is refused.
    (!text.trim().is_empty()).then(|| json!({ "type": "text", "text": text }))
}

fn blocks(message: &ModelMessage) -> Vec<Value> {
    if message.role == Role::Tool {
        return vec![json!({
            "type": "tool_result",
            "tool_use_id": message.tool_call_id,
            "content": message.content,
        })];
    }
    if let Some(Value::Array(blocks)) = &message.original {
        return blocks.clone();
    }
    let calls = message.tool_calls.iter().map(|call| {
        json!({
            "type": "tool_use",
            "id": call.id,
            "name": call.name,
            "input": input(&call.arguments),
        })
    });
    text(&message.content).into_iter().chain(calls).collect()
}

/// Two messages of one side in a row become one, because some services insist
/// on taking turns. Results count as the user's.
fn turns(messages: &[ModelMessage]) -> Vec<(&'static str, Vec<Value>)> {
    let mut turns: Vec<(&'static str, Vec<Value>)> = Vec::new();
    for message in messages {
        let role = match message.role {
            Role::System => continue,
            Role::Assistant => "assistant",
            Role::User | Role::Tool => "user",
        };
        let blocks = blocks(message);
        match turns.last_mut() {
            Some((last, all)) if *last == role => all.extend(blocks),
            _ if blocks.is_empty() => {}
            _ => turns.push((role, blocks)),
        }
    }
    turns
}

/// A history with calls needs their tools, even when none may be used now.
fn tools_of(messages: &[ModelMessage]) -> Vec<Value> {
    let mut names: Vec<&str> = messages
        .iter()
        .flat_map(|message| &message.tool_calls)
        .map(|call| call.name.as_str())
        .collect();
    names.sort_unstable();
    names.dedup();
    names
        .into_iter()
        .map(|name| json!({ "name": name, "input_schema": { "type": "object" } }))
        .collect()
}

pub(super) fn body(config: &AnthropicConfig, request: &ModelRequest) -> Value {
    let mut body = json!({
        "model": config.model,
        "max_tokens": config.max_output_tokens,
        "stream": true,
    });
    let system: Vec<&str> = request
        .messages
        .iter()
        .filter(|message| message.role == Role::System && !message.content.trim().is_empty())
        .map(|message| message.content.as_str())
        .collect();
    if !system.is_empty() {
        body["system"] = json!(system.join("\n\n"));
    }
    if let Some(temperature) = config.temperature {
        // f32 → f64 would turn 0.6 into 0.6000000238418579 in the trace.
        let rounded = (f64::from(temperature) * 1000.0).round() / 1000.0;
        body["temperature"] = json!(rounded);
    }
    let may_use = config.tools && !request.tools.is_empty();
    // Thinking only counts together with the tools it was thought with.
    let messages = if may_use {
        request.messages.clone()
    } else {
        without_thinking(request).messages
    };
    if may_use {
        body["tools"] = request.tools.iter().map(wire_tool).collect();
    } else {
        let used = tools_of(&messages);
        if !used.is_empty() {
            body["tools"] = json!(used);
            body["tool_choice"] = json!({ "type": "none" });
        }
    }
    let mut turns = turns(&messages);
    // Long work sends the same beginning again and again, which costs a tenth
    // when the service remembers it.
    if messages.last().is_some_and(|last| last.role == Role::Tool)
        && let Some(last) = turns.last_mut().and_then(|(_, blocks)| blocks.last_mut())
    {
        last["cache_control"] = json!({ "type": "ephemeral" });
    }
    body["messages"] = turns
        .into_iter()
        .map(|(role, content)| json!({ "role": role, "content": content }))
        .collect();
    body
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Event {
    MessageStart {
        message: Start,
    },
    ContentBlockStart {
        index: usize,
        content_block: Map<String, Value>,
    },
    ContentBlockDelta {
        index: usize,
        delta: Delta,
    },
    MessageDelta {
        delta: End,
        #[serde(default)]
        usage: Option<Counted>,
    },
    MessageStop,
    Error {
        error: Value,
    },
    #[serde(other)]
    Other,
}

#[derive(Deserialize)]
struct Start {
    #[serde(default)]
    usage: Option<Counted>,
}

#[derive(Deserialize)]
struct End {
    #[serde(default)]
    stop_reason: Option<String>,
}

#[derive(Deserialize)]
#[serde(tag = "type")]
enum Delta {
    #[serde(rename = "text_delta")]
    Text { text: String },
    #[serde(rename = "thinking_delta")]
    Thinking {
        #[serde(default)]
        thinking: String,
    },
    #[serde(rename = "signature_delta")]
    Signature { signature: String },
    #[serde(rename = "input_json_delta")]
    InputJson { partial_json: String },
    #[serde(other)]
    Other,
}

/// Every count is of the whole message so far.
#[derive(Default, Deserialize)]
struct Counted {
    #[serde(default)]
    input_tokens: Option<u32>,
    #[serde(default)]
    cache_read_input_tokens: Option<u32>,
    #[serde(default)]
    cache_creation_input_tokens: Option<u32>,
    #[serde(default)]
    output_tokens: Option<u32>,
}

impl Counted {
    fn update(&mut self, other: Self) {
        self.input_tokens = other.input_tokens.or(self.input_tokens);
        self.cache_read_input_tokens = other
            .cache_read_input_tokens
            .or(self.cache_read_input_tokens);
        self.cache_creation_input_tokens = other
            .cache_creation_input_tokens
            .or(self.cache_creation_input_tokens);
        self.output_tokens = other.output_tokens.or(self.output_tokens);
    }

    fn usage(&self) -> Option<Usage> {
        let output_tokens = self.output_tokens?;
        let read = [
            self.input_tokens,
            self.cache_read_input_tokens,
            self.cache_creation_input_tokens,
        ];
        Some(Usage {
            prompt_tokens: read.into_iter().flatten().fold(0, u32::saturating_add),
            output_tokens,
        })
    }
}

struct Block {
    index: usize,
    fields: Map<String, Value>,
    /// The input of a call, as far as it was written.
    written: String,
}

impl Block {
    fn is(&self, kind: &str) -> bool {
        self.fields.get("type").and_then(Value::as_str) == Some(kind)
    }

    fn add(&mut self, field: &str, more: &str) {
        match self.fields.get_mut(field) {
            Some(Value::String(text)) => text.push_str(more),
            _ => drop(self.fields.insert(field.into(), more.into())),
        }
    }

    fn field(&self, name: &str) -> String {
        self.fields
            .get(name)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned()
    }

    fn arguments(&self) -> String {
        if !self.written.is_empty() {
            return self.written.clone();
        }
        // Some services send it whole at the start.
        self.fields
            .get("input")
            .map_or_else(|| "{}".into(), Value::to_string)
    }

    /// Some services give none, and the result has to name one.
    fn id(&self) -> String {
        match self.field("id") {
            id if id.is_empty() => format!("call_{}", self.index),
            id => id,
        }
    }

    fn call(&self) -> ToolCall {
        ToolCall {
            id: self.id(),
            name: self.field("name"),
            arguments: self.arguments(),
        }
    }

    /// As it goes back to the service.
    fn whole(mut self) -> Value {
        if self.is("tool_use") {
            let input = input(&self.arguments());
            self.fields.insert("id".into(), self.id().into());
            self.fields.insert("input".into(), input);
        }
        Value::Object(self.fields)
    }
}

#[derive(Default)]
pub(super) struct Events {
    blocks: Vec<Block>,
    counted: Counted,
    finish: Option<FinishReason>,
}

impl Events {
    fn say(text: String, out: &mut Out, event: fn(String) -> ModelEvent) {
        if !text.is_empty() {
            out.push(event(text));
        }
    }

    fn begin(&mut self, index: usize, fields: Map<String, Value>, out: &mut Out) {
        let block = Block {
            index,
            fields,
            written: String::new(),
        };
        if block.is("text") {
            Self::say(block.field("text"), out, ModelEvent::TextDelta);
        } else if block.is("thinking") {
            Self::say(block.field("thinking"), out, ModelEvent::ReasoningDelta);
        }
        self.blocks.push(block);
    }

    fn go_on(&mut self, index: usize, delta: Delta, out: &mut Out) {
        out.started = true;
        let Some(block) = self.blocks.iter_mut().find(|block| block.index == index) else {
            return out.fail(ModelError::InvalidResponse {
                detail: "a piece came before its beginning".into(),
            });
        };
        match delta {
            Delta::Text { text } => {
                block.add("text", &text);
                Self::say(text, out, ModelEvent::TextDelta);
            }
            Delta::Thinking { thinking } => {
                block.add("thinking", &thinking);
                Self::say(thinking, out, ModelEvent::ReasoningDelta);
            }
            Delta::Signature { signature } => block.add("signature", &signature),
            Delta::InputJson { partial_json } => block.written.push_str(&partial_json),
            Delta::Other => {}
        }
    }
}

impl Dialect for Events {
    fn accept(&mut self, data: &str, out: &mut Out) {
        let event: Event = match serde_json::from_str(data) {
            Ok(event) => event,
            Err(error) => {
                return out.fail(ModelError::InvalidResponse {
                    detail: format!("unreadable event: {error}"),
                });
            }
        };
        match event {
            Event::MessageStart { message } => {
                self.counted.update(message.usage.unwrap_or_default());
            }
            Event::ContentBlockStart {
                index,
                content_block,
            } => self.begin(index, content_block, out),
            Event::ContentBlockDelta { index, delta } => self.go_on(index, delta, out),
            Event::MessageDelta { delta, usage } => {
                self.counted.update(usage.unwrap_or_default());
                if let Some(reason) = delta.stop_reason {
                    self.finish = Some(match reason.as_str() {
                        "end_turn" | "stop_sequence" => FinishReason::Stop,
                        "max_tokens" => FinishReason::Length,
                        _ => FinishReason::Other(reason),
                    });
                }
            }
            Event::MessageStop => self.end(out),
            Event::Error { error } => out.fail(ModelError::Interrupted {
                detail: error
                    .get("message")
                    .and_then(Value::as_str)
                    .map_or_else(|| error.to_string(), str::to_owned),
            }),
            Event::Other => {}
        }
    }

    fn end(&mut self, out: &mut Out) {
        let Some(finish) = self.finish.take() else {
            return out.cut_short();
        };
        let blocks = std::mem::take(&mut self.blocks);
        let has_calls = blocks.iter().any(|block| block.is("tool_use"));
        let has_thinking = blocks
            .iter()
            .any(|block| block.is("thinking") || block.is("redacted_thinking"));
        for block in blocks.iter().filter(|block| block.is("tool_use")) {
            out.push(ModelEvent::ToolCall(block.call()));
        }
        // Thinking that was cut off is not signed, and refused when it returns.
        if has_calls && has_thinking && finish != FinishReason::Length {
            let whole = blocks
                .into_iter()
                .filter(|block| !block.is("text") || !block.field("text").trim().is_empty())
                .map(Block::whole);
            out.push(ModelEvent::Original(whole.collect()));
        }
        out.push(ModelEvent::Completed {
            finish,
            usage: self.counted.usage(),
        });
    }
}
