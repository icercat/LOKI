//! Any service that speaks the OpenAI chat completions API, Ollama included.

use std::{collections::VecDeque, time::Duration};

use async_trait::async_trait;
use eventsource_stream::Eventsource;
use futures::{Stream, StreamExt, stream};
use loki_core::slots::{
    FinishReason, ModelDescriptor, ModelError, ModelEvent, ModelHealth, ModelProvider,
    ModelRequest, ModelStream, TimeoutPhase, WireRequest,
};
use loki_protocol::Usage;
use reqwest::{Client, RequestBuilder, Response, StatusCode, header::RETRY_AFTER};
use serde::Deserialize;
use serde_json::{Value, json};

const HEALTH_TIMEOUT: Duration = Duration::from_secs(4);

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
    #[serde(default = "default_connect")]
    pub connect_timeout_seconds: u64,
    #[serde(default = "default_first_token")]
    pub first_token_timeout_seconds: u64,
    #[serde(default = "default_idle")]
    pub idle_timeout_seconds: u64,
}

fn default_context() -> u32 {
    32_768
}
fn default_output() -> u32 {
    2_048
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

fn checked_base_url(raw: &str) -> Result<String, String> {
    let url = reqwest::Url::parse(raw).map_err(|error| format!("base_url: {error}"))?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err("base_url: must start with http:// or https://".into());
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err("base_url: put the key in api_key_env, not in the address".into());
    }
    Ok(raw.trim_end_matches('/').to_owned())
}

fn client(connect_timeout: Duration) -> Result<Client, String> {
    Client::builder()
        .connect_timeout(connect_timeout)
        .build()
        .map_err(|error| error.to_string())
}

/// The whole error chain: reqwest hides "connection refused" in its source.
fn describe(error: &reqwest::Error) -> String {
    let mut parts = vec![error.to_string()];
    let mut source = std::error::Error::source(error);
    while let Some(inner) = source {
        parts.push(inner.to_string());
        source = inner.source();
    }
    parts.dedup();
    parts.join(": ")
}

fn sending_failed(error: &reqwest::Error) -> ModelError {
    if error.is_timeout() {
        return ModelError::TimedOut {
            phase: TimeoutPhase::Connect,
        };
    }
    ModelError::Unreachable {
        detail: describe(error),
    }
}

async fn checked(response: Response) -> Result<Response, ModelError> {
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
    let list: ModelList =
        checked(response)
            .await?
            .json()
            .await
            .map_err(|error| ModelError::InvalidResponse {
                detail: describe(&error),
            })?;
    Ok(list.data.into_iter().map(|model| model.id).collect())
}

fn authorized(request: RequestBuilder, key: Option<&str>) -> RequestBuilder {
    match key {
        Some(key) => request.bearer_auth(key),
        None => request,
    }
}

/// For the settings screen: what a service offers before it is configured.
pub async fn list_models(base_url: &str, key: Option<&str>) -> Result<Vec<String>, ModelError> {
    let invalid = |detail| ModelError::Unreachable { detail };
    let base_url = checked_base_url(base_url).map_err(invalid)?;
    let client = client(HEALTH_TIMEOUT).map_err(invalid)?;
    fetch_models(&client, &base_url, key).await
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
            client: client(Duration::from_secs(config.connect_timeout_seconds))?,
            base_url: checked_base_url(&config.base_url)?,
            api_key: api_key.filter(|key| !key.is_empty()),
            config,
        })
    }

    fn body(&self, request: &ModelRequest) -> Value {
        let messages: Vec<_> = request
            .messages
            .iter()
            .map(|m| json!({ "role": m.role.as_str(), "content": m.content }))
            .collect();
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

    async fn stream_chat(&self, request: ModelRequest) -> Result<ModelStream, ModelError> {
        let WireRequest { endpoint, body } = self.wire_request(&request);
        let first_token = Duration::from_secs(self.config.first_token_timeout_seconds);
        let request = authorized(self.client.post(endpoint), self.api_key.as_deref()).json(&body);
        let response = tokio::time::timeout(first_token, request.send())
            .await
            .map_err(|_| ModelError::TimedOut {
                phase: TimeoutPhase::FirstToken,
            })?
            .map_err(|error| sending_failed(&error))?;
        let response = checked(response).await?;
        let idle = Duration::from_secs(self.config.idle_timeout_seconds);
        Ok(decode(response.bytes_stream(), first_token, idle).boxed())
    }
}

struct Decoder<S> {
    source: S,
    ready: VecDeque<Result<ModelEvent, ModelError>>,
    finish: Option<FinishReason>,
    usage: Option<Usage>,
    started: bool,
    done: bool,
}

/// Turns server-sent events into model events. Usage arrives in a chunk after
/// the finish reason, so completion is only announced at the end.
fn decode<B, E>(
    bytes: impl Stream<Item = Result<B, E>> + Send + 'static,
    first_token: Duration,
    idle: Duration,
) -> impl Stream<Item = Result<ModelEvent, ModelError>> + Send
where
    B: AsRef<[u8]> + Send + 'static,
    E: std::fmt::Display + Send + 'static,
{
    let decoder = Decoder {
        source: Box::pin(bytes.eventsource()),
        ready: VecDeque::new(),
        finish: None,
        usage: None,
        started: false,
        done: false,
    };
    stream::unfold(decoder, move |mut decoder| async move {
        loop {
            if let Some(event) = decoder.ready.pop_front() {
                return Some((event, decoder));
            }
            if decoder.done {
                return None;
            }
            let (wait, phase) = if decoder.started {
                (idle, TimeoutPhase::Idle)
            } else {
                (first_token, TimeoutPhase::FirstToken)
            };
            match tokio::time::timeout(wait, decoder.source.next()).await {
                Err(_) => decoder.fail(ModelError::TimedOut { phase }),
                Ok(None) => decoder.end(),
                Ok(Some(Err(error))) => decoder.fail(ModelError::Interrupted {
                    detail: error.to_string(),
                }),
                Ok(Some(Ok(event))) if event.data.trim() == "[DONE]" => decoder.end(),
                Ok(Some(Ok(event))) => decoder.accept(&event.data),
            }
        }
    })
}

impl<S> Decoder<S> {
    fn fail(&mut self, error: ModelError) {
        self.ready.push_back(Err(error));
        self.done = true;
    }

    fn end(&mut self) {
        match self.finish.take() {
            Some(finish) => {
                self.ready.push_back(Ok(ModelEvent::Completed {
                    finish,
                    usage: self.usage,
                }));
                self.done = true;
            }
            None => self.fail(ModelError::Interrupted {
                detail: "the stream ended before the reply was complete".into(),
            }),
        }
    }

    fn accept(&mut self, data: &str) {
        let chunk: Chunk = match serde_json::from_str(data) {
            Ok(chunk) => chunk,
            Err(error) => {
                return self.fail(ModelError::InvalidResponse {
                    detail: format!("unreadable chunk: {error}"),
                });
            }
        };
        if let Some(error) = chunk.error {
            return self.fail(ModelError::Interrupted {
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
        } = choice.delta;
        if let Some(text) = reasoning
            .or(reasoning_content)
            .filter(|text| !text.is_empty())
        {
            self.started = true;
            self.ready.push_back(Ok(ModelEvent::ReasoningDelta(text)));
        }
        if let Some(text) = content.filter(|text| !text.is_empty()) {
            self.started = true;
            self.ready.push_back(Ok(ModelEvent::TextDelta(text)));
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
