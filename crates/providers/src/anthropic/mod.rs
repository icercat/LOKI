//! Any service that speaks the Anthropic Messages API. Ollama, llama.cpp and
//! many others do, besides Anthropic's own.

mod look;
mod wire;

use std::{
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

use async_trait::async_trait;
use futures::StreamExt;
use loki_core::slots::{
    ModelDescriptor, ModelError, ModelHealth, ModelProvider, ModelRequest, ModelStream,
    TimeoutPhase, WireRequest,
};
use reqwest::{Client, RequestBuilder, Response, redirect::Policy};
use serde::Deserialize;
use serde_json::Value;

pub use look::AnthropicOnlooker;

use crate::{
    events::decode,
    openai::{
        HEALTH_TIMEOUT, built, checked, checked_base_url, client_for, refuses_tools, sending_failed,
    },
};

/// The one that every compatible service knows.
const VERSION: &str = "2023-06-01";
/// As many models as one page can hold.
const EVERY_MODEL: &str = "models?limit=1000";

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AnthropicConfig {
    /// For example `https://api.anthropic.com`. The version may be left out.
    pub base_url: String,
    pub model: String,
    /// The name of an environment variable, never the key itself.
    #[serde(default)]
    pub api_key_env: Option<String>,
    #[serde(default = "default_context")]
    pub context_tokens: u32,
    /// Has to hold the thinking too, which many models do unasked.
    #[serde(default = "default_output")]
    pub max_output_tokens: u32,
    /// Sent only when set. Newer models of Anthropic refuse it.
    #[serde(default)]
    pub temperature: Option<f32>,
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
    8_192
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
/// The service sends signs of life while it thinks.
fn default_idle() -> u64 {
    60
}

pub struct AnthropicCompatible {
    service: Service,
    config: AnthropicConfig,
}

/// The address with its version, which people leave out as often as not.
fn versioned(base_url: &str) -> Result<String, String> {
    let base_url = checked_base_url(base_url)?;
    Ok(if base_url.ends_with("/v1") {
        base_url
    } else {
        format!("{base_url}/v1")
    })
}

pub(super) struct Service {
    client: Client,
    base_url: String,
    key: Option<String>,
    /// Some take the key only in the older header. Sending both is not allowed.
    in_older_header: AtomicBool,
}

impl Service {
    pub(super) fn new(
        base_url: &str,
        key: Option<String>,
        connect: Duration,
    ) -> Result<Self, String> {
        let base_url = versioned(base_url)?;
        Ok(Self {
            // The older header would follow to wherever the service points.
            client: built(client_for(&base_url, connect).redirect(Policy::none()))?,
            base_url,
            key: key.filter(|key| !key.is_empty()),
            in_older_header: AtomicBool::new(false),
        })
    }

    fn endpoint(&self) -> String {
        format!("{}/messages", self.base_url)
    }

    async fn send(&self, request: RequestBuilder) -> Result<Response, ModelError> {
        let request = request.header("anthropic-version", VERSION);
        let Some(key) = &self.key else {
            return sent(request).await;
        };
        let with_key = |request: RequestBuilder, is_older: bool| {
            if is_older {
                request.header("x-api-key", key)
            } else {
                request.bearer_auth(key)
            }
        };
        let is_older = self.in_older_header.load(Ordering::Relaxed);
        let again = request.try_clone();
        match (sent(with_key(request, is_older)).await, again) {
            (Err(ModelError::Unauthorized), Some(again)) => {
                let response = sent(with_key(again, !is_older)).await?;
                self.in_older_header.store(!is_older, Ordering::Relaxed);
                Ok(response)
            }
            (answer, _) => answer,
        }
    }

    pub(super) async fn post(&self, body: &Value) -> Result<Response, ModelError> {
        self.send(self.client.post(self.endpoint()).json(body))
            .await
    }

    async fn models(&self) -> Result<Vec<String>, ModelError> {
        let request = self
            .client
            .get(format!("{}/{EVERY_MODEL}", self.base_url))
            .timeout(HEALTH_TIMEOUT);
        crate::openai::model_names(self.send(request).await?).await
    }
}

async fn sent(request: RequestBuilder) -> Result<Response, ModelError> {
    let response = request
        .send()
        .await
        .map_err(|error| sending_failed(&error))?;
    checked(response).await
}

pub(crate) async fn list_models(
    base_url: &str,
    key: Option<&str>,
) -> Result<Vec<String>, ModelError> {
    Service::new(base_url, key.map(str::to_owned), HEALTH_TIMEOUT)
        .map_err(|detail| ModelError::Unreachable { detail })?
        .models()
        .await
}

/// The service no longer takes the thinking it is given back.
fn refuses_thinking(error: &ModelError) -> bool {
    matches!(error, ModelError::Rejected { status: 400, body }
        if body.to_lowercase().contains("thinking"))
}

impl AnthropicCompatible {
    pub fn new(config: AnthropicConfig, api_key: Option<String>) -> Result<Self, String> {
        if config.model.trim().is_empty() {
            return Err("model: must not be empty".into());
        }
        if config.max_output_tokens >= config.context_tokens {
            return Err("max_output_tokens: must be smaller than context_tokens".into());
        }
        let connect = Duration::from_secs(config.connect_timeout_seconds);
        Ok(Self {
            service: Service::new(&config.base_url, api_key, connect)?,
            config,
        })
    }

    async fn open(&self, request: &ModelRequest) -> Result<Response, ModelError> {
        let body = wire::body(&self.config, request);
        let answer = self.service.post(&body).await;
        let answer = match answer {
            Err(error) if refuses_thinking(&error) && wire::has_thinking(request) => {
                tracing::warn!(?error, "asking again without the earlier thinking");
                let body = wire::body(&self.config, &wire::without_thinking(request));
                self.service.post(&body).await
            }
            answer => answer,
        };
        answer.map_err(|error| {
            if body.get("tools").is_some() && refuses_tools(&error) {
                ModelError::ToolsUnsupported
            } else {
                error
            }
        })
    }
}

#[async_trait]
impl ModelProvider for AnthropicCompatible {
    fn descriptor(&self) -> ModelDescriptor {
        ModelDescriptor {
            kind: "anthropic_compatible".into(),
            model: self.config.model.clone(),
            context_tokens: self.config.context_tokens,
            max_output_tokens: self.config.max_output_tokens,
        }
    }

    async fn health(&self) -> Result<ModelHealth, ModelError> {
        match self.service.models().await {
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
            endpoint: self.service.endpoint(),
            body: wire::body(&self.config, request),
        }
    }

    async fn stream_chat(&self, request: ModelRequest) -> Result<ModelStream, ModelError> {
        let first_token = Duration::from_secs(self.config.first_token_timeout_seconds);
        let response = tokio::time::timeout(first_token, self.open(&request))
            .await
            .map_err(|_| ModelError::TimedOut {
                phase: TimeoutPhase::FirstToken,
            })??;
        let idle = Duration::from_secs(self.config.idle_timeout_seconds);
        let events = wire::Events::default();
        Ok(decode(response.bytes_stream(), events, first_token, idle).boxed())
    }
}
