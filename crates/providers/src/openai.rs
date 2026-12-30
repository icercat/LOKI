//! Any service that speaks the OpenAI chat completions API, Ollama included.

use std::{net::IpAddr, time::Duration};

use async_trait::async_trait;
use futures::StreamExt;
use loki_core::slots::{
    FinishReason, ModelDescriptor, ModelError, ModelEvent, ModelHealth, ModelMessage,
    ModelProvider, ModelRequest, ModelStream, OmniInput, TimeoutPhase, ToolCall, ToolSpec,
    WireRequest,
};
use loki_protocol::Usage;
use reqwest::{Client, ClientBuilder, RequestBuilder, Response, StatusCode, header::RETRY_AFTER};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::events::{Dialect, Out, decode};
use crate::omni;

pub(crate) const HEALTH_TIMEOUT: Duration = Duration::from_secs(4);

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OpenAiConfig {
    /// Up to and including the version, for example `http://127.0.0.1:11434/v1`.
    pub base_url: String,
    pub model: String,
    /// The name of an environment variable, never the key itself.
    #[serde(default)]
    pub api_key_env: Option<String>,
    #[serde(default = "default_context")]
    pub context_tokens: u32,
    #[serde(default = "default_output")]
    pub max_output_tokens: u32,
    #[serde(default)]
    pub temperature: Option<f32>,
    /// Sent only when set. Ollama turns thinking off with "none".
    #[serde(default)]
    pub reasoning_effort: Option<String>,
    /// Turn off for a model that writes tool calls as plain text.
    #[serde(default = "default_tools")]
    pub tools: bool,
    #[serde(default = "default_connect")]
    pub connect_timeout_seconds: u64,
    #[serde(default = "default_first_token")]
    pub first_token_timeout_seconds: u64,
    #[serde(default = "default_idle")]
    pub idle_timeout_seconds: u64,
}

pub(crate) fn default_context() -> u32 {
    32_768
}
pub(crate) fn default_output() -> u32 {
    2_048
}
fn default_tools() -> bool {
    true
}
fn default_connect() -> u64 {
    10
}
fn default_first_token() -> u64 {
    180
}
fn default_idle() -> u64 {
    30
}

pub struct OpenAiCompatible {
    client: Client,
    config: OpenAiConfig,
    base_url: String,
    api_key: Option<String>,
}

#[derive(Deserialize)]
struct Chunk {
    #[serde(default)]
    choices: Vec<Choice>,
    #[serde(default)]
    usage: Option<WireUsage>,
    #[serde(default)]
    error: Option<Value>,
}

#[derive(Deserialize)]
struct Choice {
    #[serde(default)]
    delta: Delta,
    #[serde(default)]
    finish_reason: Option<String>,
}

#[derive(Default, Deserialize)]
struct Delta {
    #[serde(default)]
    content: Option<String>,
    /// Ollama and OpenRouter say `reasoning`; vLLM and DeepSeek `reasoning_content`.
    #[serde(default)]
    reasoning: Option<String>,
    #[serde(default)]
    reasoning_content: Option<String>,
    #[serde(default)]
    tool_calls: Option<Vec<CallPiece>>,
}

/// The first piece of a call has its name; the arguments follow in pieces.
#[derive(Deserialize)]
struct CallPiece {
    #[serde(default)]
    index: Option<usize>,
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    function: Option<FunctionPiece>,
}

#[derive(Deserialize)]
struct FunctionPiece {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    arguments: Option<Value>,
}

struct Call {
    index: Option<usize>,
    id: Option<String>,
    name: String,
    arguments: String,
}

#[derive(Deserialize)]
struct WireUsage {
    #[serde(default)]
    prompt_tokens: u32,
    #[serde(default)]
    completion_tokens: u32,
}

#[derive(Deserialize)]
struct ModelList {
    #[serde(default)]
    data: Vec<ListedModel>,
}

#[derive(Deserialize)]
struct ListedModel {
    id: String,
}

pub(crate) fn checked_base_url(raw: &str) -> Result<String, String> {
    let url = reqwest::Url::parse(raw).map_err(|error| format!("base_url: {error}"))?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err("base_url: must start with http:// or https://".into());
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err("base_url: put the key in api_key_env, not in the address".into());
    }
    Ok(raw.trim_end_matches('/').to_owned())
}

pub(crate) fn is_this_computer(base_url: &str) -> bool {
    let Ok(url) = reqwest::Url::parse(base_url) else {
        return false;
    };
    let host = url.host_str().unwrap_or_default();
    let address = host.trim_matches(['[', ']']).parse::<IpAddr>();
    host == "localhost" || address.is_ok_and(|address| address.is_loopback())
}

pub(crate) fn client(base_url: &str, connect_timeout: Duration) -> Result<Client, String> {
    built(client_for(base_url, connect_timeout))
}

pub(crate) fn built(builder: ClientBuilder) -> Result<Client, String> {
    builder.build().map_err(|error| error.to_string())
}

pub(crate) fn client_for(base_url: &str, connect_timeout: Duration) -> ClientBuilder {
    let builder = Client::builder().connect_timeout(connect_timeout);
    // A proxy could not reach it, and would see what is sent.
    if is_this_computer(base_url) {
        builder.no_proxy()
    } else {
        builder
    }
}

/// The whole error chain: reqwest hides "connection refused" in its source.
pub(crate) fn describe(error: &reqwest::Error) -> String {
    let mut parts = vec![error.to_string()];
    let mut source = std::error::Error::source(error);
    while let Some(inner) = source {
        parts.push(inner.to_string());
        source = inner.source();
    }
    parts.dedup();
    parts.join(": ")
}

pub(crate) fn sending_failed(error: &reqwest::Error) -> ModelError {
    if error.is_timeout() {
        return ModelError::TimedOut {
            phase: TimeoutPhase::Connect,
        };
    }
    ModelError::Unreachable {
        detail: describe(error),
    }
}

pub(crate) async fn checked(response: Response) -> Result<Response, ModelError> {
    let status = response.status();
    if status.is_success() {
        return Ok(response);
    }
    Err(match status {
        StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => ModelError::Unauthorized,
        StatusCode::TOO_MANY_REQUESTS => ModelError::RateLimited {
            retry_after: response
                .headers()
                .get(RETRY_AFTER)
                .and_then(|value| value.to_str().ok()?.parse().ok())
                .map(Duration::from_secs),
        },
        _ => ModelError::Rejected {
            status: status.as_u16(),
            body: response.text().await.unwrap_or_default(),
        },
    })
}

async fn fetch_models(
    client: &Client,
    base_url: &str,
    key: Option<&str>,
) -> Result<Vec<String>, ModelError> {
    let request = client
        .get(format!("{base_url}/models"))
        .timeout(HEALTH_TIMEOUT);
    let response = authorized(request, key)
        .send()
        .await
        .map_err(|error| sending_failed(&error))?;
    model_names(checked(response).await?).await
}

pub(crate) async fn model_names(response: Response) -> Result<Vec<String>, ModelError> {
    let list: ModelList = response
        .json()
        .await
        .map_err(|error| ModelError::InvalidResponse {
            detail: describe(&error),
        })?;
    Ok(list.data.into_iter().map(|model| model.id).collect())
}

pub(crate) fn authorized(request: RequestBuilder, key: Option<&str>) -> RequestBuilder {
    match key {
        Some(key) => request.bearer_auth(key),
        None => request,
    }
}

pub(crate) async fn list_models(
    base_url: &str,
    key: Option<&str>,
) -> Result<Vec<String>, ModelError> {
    let invalid = |detail| ModelError::Unreachable { detail };
    let base_url = checked_base_url(base_url).map_err(invalid)?;
    let client = client(&base_url, HEALTH_TIMEOUT).map_err(invalid)?;
    fetch_models(&client, &base_url, key).await
}

pub(crate) fn wire_message(message: &ModelMessage) -> Value {
    let mut wire = json!({ "role": message.role.as_str(), "content": message.content });
    if !message.tool_calls.is_empty() {
        wire["tool_calls"] = message
            .tool_calls
            .iter()
            .map(|call| {
                // Some services reject a history with arguments that do not parse.
                let is_json = serde_json::from_str::<Value>(&call.arguments).is_ok();
                let arguments = if is_json { &call.arguments } else { "{}" };
                json!({
                    "id": call.id,
                    "type": "function",
                    "function": { "name": call.name, "arguments": arguments },
                })
            })
            .collect();
    }
    if let Some(id) = &message.tool_call_id {
        wire["tool_call_id"] = json!(id);
    }
    wire
}

pub(crate) fn wire_tool(tool: &ToolSpec) -> Value {
    json!({
        "type": "function",
        "function": {
            "name": tool.name,
            "description": tool.description,
            "parameters": tool.parameters,
        },
    })
}

/// There is no standard code for this, only the service's own words.
pub(crate) fn refuses_tools(error: &ModelError) -> bool {
    let ModelError::Rejected { status, body } = error else {
        return false;
    };
    let body = body.to_lowercase();
    matches!(status, 400 | 404 | 422 | 501)
        && ["tool", "function call"]
            .iter()
            .any(|word| body.contains(word))
        && ["support", "not enabled", "requires", "unavailable"]
            .iter()
            .any(|word| body.contains(word))
}

impl OpenAiCompatible {
    pub fn new(config: OpenAiConfig, api_key: Option<String>) -> Result<Self, String> {
        if config.model.trim().is_empty() {
            return Err("model: must not be empty".into());
        }
        if config.max_output_tokens >= config.context_tokens {
            return Err("max_output_tokens: must be smaller than context_tokens".into());
        }
        Ok(Self {
            client: client(
                &config.base_url,
                Duration::from_secs(config.connect_timeout_seconds),
            )?,
            base_url: checked_base_url(&config.base_url)?,
            api_key: api_key.filter(|key| !key.is_empty()),
            config,
        })
    }

    fn body(&self, request: &ModelRequest) -> Value {
        let messages: Vec<_> = request.messages.iter().map(wire_message).collect();
        let mut body = json!({
            "model": self.config.model,
            "messages": messages,
            "max_tokens": self.config.max_output_tokens,
            "stream": true,
            "stream_options": { "include_usage": true },
        });
        if let Some(temperature) = self.config.temperature {
            // f32 → f64 would turn 0.6 into 0.6000000238418579 in the trace.
            let rounded = (f64::from(temperature) * 1000.0).round() / 1000.0;
            body["temperature"] = json!(rounded);
        }
        if self.config.tools && !request.tools.is_empty() {
            body["tools"] = request.tools.iter().map(wire_tool).collect();
        }
        if let Some(effort) = &self.config.reasoning_effort {
            body["reasoning_effort"] = json!(effort);
        }
        body
    }
}

#[async_trait]
impl ModelProvider for OpenAiCompatible {
    fn descriptor(&self) -> ModelDescriptor {
        ModelDescriptor {
            kind: "openai_compatible".into(),
            model: self.config.model.clone(),
            context_tokens: self.config.context_tokens,
            max_output_tokens: self.config.max_output_tokens,
        }
    }

    async fn health(&self) -> Result<ModelHealth, ModelError> {
        match fetch_models(&self.client, &self.base_url, self.api_key.as_deref()).await {
            Ok(models) => Ok(ModelHealth {
                model_available: Some(models.contains(&self.config.model)),
            }),
            // Reachable, but without a model list.
            Err(ModelError::Rejected { .. } | ModelError::InvalidResponse { .. }) => {
                Ok(ModelHealth {
                    model_available: None,
                })
            }
            Err(error) => Err(error),
        }
    }

    fn wire_request(&self, request: &ModelRequest) -> WireRequest {
        WireRequest {
            endpoint: format!("{}/chat/completions", self.base_url),
            body: self.body(request),
        }
    }

    fn supports_omni(&self) -> bool {
        self.config.base_url == omni::BASE_URL && self.config.model == omni::MODEL
    }

    async fn stream_omni(
        &self,
        request: ModelRequest,
        turn_id: &str,
        input: OmniInput,
    ) -> Result<ModelStream, ModelError> {
        if !self.supports_omni() {
            return Err(ModelError::Unreachable {
                detail: "Omni 僅能使用本機 Qwen2.5-Omni-3B 服務。".into(),
            });
        }
        // Keep the private extension out of wire_request(), retries and messages.
        let mut body = self.body(&request);
        attach_omni(&mut body, turn_id, input);
        let client = omni::client(Duration::from_secs(self.config.connect_timeout_seconds))
            .map_err(|error| sending_failed(&error))?;
        let post = client
            .post(format!("{}/chat/completions", omni::BASE_URL))
            .json(&body);
        drop(body);
        let first_token = Duration::from_secs(self.config.first_token_timeout_seconds.max(180));
        let response = send(post, first_token).await?;
        // Validation failures may quote the entire private request. Never
        // read an HTTP error body or pass along diagnostics from the SSE feed.
        if !response.status().is_success() {
            return Err(ModelError::Rejected {
                status: response.status().as_u16(),
                body: "本機 Omni 無法處理這筆訊息。".into(),
            });
        }
        let idle = Duration::from_secs(self.config.idle_timeout_seconds);
        Ok(decode(
            response.bytes_stream(),
            Chunks::default(),
            first_token,
            idle,
        )
        .map(|event| event.map_err(redact_omni_error))
        .boxed())
    }

    async fn stream_chat(&self, request: ModelRequest) -> Result<ModelStream, ModelError> {
        let wire = self.wire_request(&request);
        let retry = self.no_thinking_retry(&wire);
        let stream = self.send_chat(wire).await?;
        let Some(retry) = retry else {
            return Ok(stream);
        };
        let service = Self {
            client: self.client.clone(),
            config: self.config.clone(),
            base_url: self.base_url.clone(),
            api_key: self.api_key.clone(),
        };
        // Some Ollama/Qwen versions stop after reasoning without a visible reply.
        // Keep streaming the original events, but withhold that single empty stop.
        let start = (stream, Some((service, retry)), false);
        Ok(futures::stream::unfold(
            start,
            |(mut stream, mut fallback, mut thinking)| async move {
                loop {
                    let event = stream.next().await?;
                    match &event {
                        Ok(ModelEvent::ReasoningDelta(text)) => thinking |= !text.trim().is_empty(),
                        Ok(ModelEvent::TextDelta(text)) if text.trim().is_empty() => {}
                        Ok(ModelEvent::Completed {
                            finish: FinishReason::Stop,
                            ..
                        }) if thinking => {
                            if let Some((service, retry)) = fallback.take() {
                                tracing::info!(
                                    "reasoning-only response; retrying once without thinking"
                                );
                                match service.send_chat(retry).await {
                                    Ok(next) => {
                                        stream = next;
                                        continue;
                                    }
                                    Err(error) => {
                                        stream = futures::stream::iter([Err(error)]).boxed()
                                    }
                                }
                                continue;
                            }
                        }
                        _ => fallback = None,
                    }
                    return Some((event, (stream, fallback, thinking)));
                }
            },
        )
        .boxed())
    }
}

impl OpenAiCompatible {
    fn no_thinking_retry(&self, wire: &WireRequest) -> Option<WireRequest> {
        let url = reqwest::Url::parse(&self.base_url).ok()?;
        let ollama = url.port() == Some(11434)
            || url.host_str() == Some("ollama")
            || (is_this_computer(&self.base_url)
                && self.config.model.to_ascii_lowercase().contains("qwen3"));
        if !ollama || self.config.reasoning_effort.as_deref() == Some("none") {
            return None;
        }
        let mut body = wire.body.clone();
        body["reasoning_effort"] = json!("none");
        let messages = body["messages"].as_array_mut()?;
        messages.push(json!({"role":"system", "content":"請直接給使用者最終回答，不要輸出思考過程。 /no_think"}));
        Some(WireRequest {
            endpoint: wire.endpoint.clone(),
            body,
        })
    }

    async fn send_chat(&self, wire: WireRequest) -> Result<ModelStream, ModelError> {
        let WireRequest { endpoint, body } = wire;
        let first_token = Duration::from_secs(self.config.first_token_timeout_seconds);
        let sends_tools = body.get("tools").is_some();
        let request = authorized(self.client.post(endpoint), self.api_key.as_deref()).json(&body);
        let response = send(request, first_token).await?;
        let response = checked(response).await.map_err(|error| {
            if sends_tools && refuses_tools(&error) {
                ModelError::ToolsUnsupported
            } else {
                error
            }
        })?;
        let idle = Duration::from_secs(self.config.idle_timeout_seconds);
        Ok(decode(
            response.bytes_stream(),
            Chunks::default(),
            first_token,
            idle,
        )
        .boxed())
    }
}

async fn send(request: RequestBuilder, first_token: Duration) -> Result<Response, ModelError> {
    tokio::time::timeout(first_token, request.send())
        .await
        .map_err(|_| ModelError::TimedOut {
            phase: TimeoutPhase::FirstToken,
        })?
        .map_err(|error| sending_failed(&error))
}

fn attach_omni(body: &mut Value, turn_id: &str, input: OmniInput) {
    let mut private = json!({"turn_id": turn_id, "speak": input.speak});
    if let Some(audio) = input.audio {
        private["audio"] = Value::String(audio);
    }
    if let Some(image) = input.image {
        private["image"] = Value::String(image);
    }
    body["omni"] = private;
}

fn redact_omni_error(error: ModelError) -> ModelError {
    match error {
        ModelError::TimedOut { .. } => error,
        _ => ModelError::Interrupted {
            detail: "本機 Omni 回覆中斷或格式錯誤。".into(),
        },
    }
}

/// Usage arrives in a chunk after the finish reason, so completion is only
/// announced at the end.
#[derive(Default)]
struct Chunks {
    finish: Option<FinishReason>,
    usage: Option<Usage>,
    calls: Vec<Call>,
}

impl Dialect for Chunks {
    fn end(&mut self, out: &mut Out) {
        match self.finish.take() {
            Some(finish) => {
                for (place, call) in std::mem::take(&mut self.calls).into_iter().enumerate() {
                    out.push(ModelEvent::ToolCall(ToolCall {
                        id: call.id.unwrap_or_else(|| format!("call_{place}")),
                        name: call.name,
                        arguments: call.arguments,
                    }));
                }
                out.push(ModelEvent::Completed {
                    finish,
                    usage: self.usage,
                });
            }
            None => out.cut_short(),
        }
    }

    fn accept(&mut self, data: &str, out: &mut Out) {
        let chunk: Chunk = match serde_json::from_str(data) {
            Ok(chunk) => chunk,
            Err(error) => {
                return out.fail(ModelError::InvalidResponse {
                    detail: format!("unreadable chunk: {error}"),
                });
            }
        };
        if let Some(error) = chunk.error {
            return out.fail(ModelError::Interrupted {
                detail: error
                    .get("message")
                    .and_then(Value::as_str)
                    .map_or_else(|| error.to_string(), str::to_owned),
            });
        }
        if let Some(usage) = chunk.usage {
            self.usage = Some(Usage {
                prompt_tokens: usage.prompt_tokens,
                output_tokens: usage.completion_tokens,
            });
        }
        let Some(choice) = chunk.choices.into_iter().next() else {
            return;
        };
        let Delta {
            content,
            reasoning,
            reasoning_content,
            tool_calls,
        } = choice.delta;
        if let Some(text) = reasoning
            .or(reasoning_content)
            .filter(|text| !text.is_empty())
        {
            out.started = true;
            out.push(ModelEvent::ReasoningDelta(text));
        }
        if let Some(text) = content.filter(|text| !text.is_empty()) {
            out.started = true;
            out.push(ModelEvent::TextDelta(text));
        }
        for piece in tool_calls.into_iter().flatten() {
            out.started = true;
            self.accept_call(piece);
        }
        if let Some(reason) = choice.finish_reason {
            self.finish = Some(match reason.as_str() {
                "stop" => FinishReason::Stop,
                "length" => FinishReason::Length,
                _ => FinishReason::Other(reason),
            });
        }
    }
}

impl Chunks {
    /// Pieces belong together by index. Services that leave it out send every
    /// call whole, or continue the last one without repeating its id.
    fn accept_call(&mut self, piece: CallPiece) {
        let id = piece.id.filter(|id| !id.is_empty());
        let (name, arguments) = piece
            .function
            .map_or((None, None), |function| (function.name, function.arguments));
        let known = match piece.index {
            Some(index) => self.calls.iter().position(|call| call.index == Some(index)),
            None if id.is_some() => self.calls.iter().position(|call| call.id == id),
            None if name.is_some() => None,
            None => self.calls.len().checked_sub(1),
        };
        let place = known.unwrap_or_else(|| {
            self.calls.push(Call {
                index: piece.index,
                id: None,
                name: String::new(),
                arguments: String::new(),
            });
            self.calls.len() - 1
        });
        let call = &mut self.calls[place];
        if call.id.is_none() {
            call.id = id;
        }
        if let Some(name) = name.filter(|_| call.name.is_empty()) {
            call.name = name;
        }
        match arguments {
            Some(Value::String(text)) => call.arguments.push_str(&text),
            None | Some(Value::Null) => {}
            // A few servers send the object itself.
            Some(whole) => call.arguments = whole.to_string(),
        }
    }
}

#[cfg(test)]
mod omni_tests {
    use super::*;
    use loki_core::slots::Role;

    fn service(url: &str, model: &str) -> OpenAiCompatible {
        let config = serde_json::from_value(json!({"base_url": url, "model": model})).unwrap();
        OpenAiCompatible::new(config, None).unwrap()
    }

    #[test]
    fn only_exact_local_pair_can_receive_media() {
        assert!(service(omni::BASE_URL, omni::MODEL).supports_omni());
        for url in [
            "http://localhost:18094/v1",
            "http://127.0.0.1:18094/v1/",
            "http://127.0.0.1:18093/v1",
            "https://example.org/v1",
        ] {
            assert!(!service(url, omni::MODEL).supports_omni());
        }
        assert!(!service(omni::BASE_URL, "other-model").supports_omni());
    }

    #[test]
    fn private_fields_are_separate_from_messages_and_diagnostics() {
        let provider = service(omni::BASE_URL, omni::MODEL);
        let mut user = ModelMessage::new(Role::User, "🎙️ 語音訊息");
        user.original = Some(json!({"audio": "private-input"}));
        let request = ModelRequest {
            messages: vec![user],
            tools: vec![],
        };
        let trace = provider.wire_request(&request);
        let mut body = provider.body(&request);
        let input = OmniInput {
            audio: Some("private-input".into()),
            image: None,
            speak: true,
        };
        attach_omni(&mut body, "t", input);
        assert_eq!(
            body["omni"],
            json!({"turn_id":"t","audio":"private-input","speak":true})
        );
        assert_eq!(body["messages"], trace.body["messages"]);
        assert!(trace.body.get("omni").is_none());
        assert!(!trace.body.to_string().contains("private-input"));
        let error = redact_omni_error(ModelError::Interrupted {
            detail: "private-input".into(),
        });
        assert!(!error.to_string().contains("private-input"));
    }
}
