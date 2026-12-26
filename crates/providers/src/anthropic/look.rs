//! Questions about single pictures.

use std::time::Duration;

use async_trait::async_trait;
use base64::{Engine, engine::general_purpose::STANDARD};
use loki_core::slots::{Glimpse, ModelError, Onlooker, TimeoutPhase};
use serde_json::{Value, json};

use super::{AnthropicConfig, Service};
use crate::{
    onlook::{Ask, Eyes, TIMEOUT, question_about, report, rules, without_thinking},
    openai::describe,
};

pub struct AnthropicOnlooker {
    service: Service,
    config: AnthropicConfig,
    system: String,
}

impl AnthropicOnlooker {
    pub fn new(
        config: AnthropicConfig,
        api_key: Option<String>,
        personality: &str,
    ) -> Result<Self, String> {
        let connect = Duration::from_secs(config.connect_timeout_seconds);
        Ok(Self {
            service: Service::new(&config.base_url, api_key, connect)?,
            system: rules(personality),
            config,
        })
    }

    async fn send(&self, body: &Value) -> Result<Value, ModelError> {
        let response = self.service.post(body).await?;
        response
            .json()
            .await
            .map_err(|error| ModelError::InvalidResponse {
                detail: describe(&error),
            })
    }

    /// Empty when the model spent everything on thinking.
    async fn ask(&self, jpeg: &[u8], system: &str, text: &str) -> Result<String, ModelError> {
        let body = json!({
            "model": self.config.model,
            "max_tokens": self.config.max_output_tokens,
            "system": system,
            "messages": [{ "role": "user", "content": [
                { "type": "image", "source": {
                    "type": "base64",
                    "media_type": "image/jpeg",
                    "data": STANDARD.encode(jpeg),
                } },
                { "type": "text", "text": text },
            ] }],
        });
        let answer = tokio::time::timeout(TIMEOUT, self.send(&body))
            .await
            .map_err(|_| ModelError::TimedOut {
                phase: TimeoutPhase::FirstToken,
            })??;
        let Some(blocks) = answer["content"].as_array() else {
            return Err(ModelError::InvalidResponse {
                detail: "the answer has no content".into(),
            });
        };
        Ok(blocks
            .iter()
            .filter_map(|block| block["text"].as_str())
            .collect())
    }
}

#[async_trait]
impl Onlooker for AnthropicOnlooker {
    async fn describe_screen(
        &self,
        jpeg: &[u8],
    ) -> Result<loki_core::slots::ScreenReport, ModelError> {
        let answer = self.look(jpeg, crate::onlook::DIRECT).await?;
        Ok(crate::onlook::description(&answer))
    }

    async fn observe(
        &self,
        glimpse: &Glimpse,
    ) -> Result<loki_core::slots::ScreenReport, ModelError> {
        let ask = question_about(glimpse);
        let answer = self.ask(&glimpse.jpeg, &self.system, &ask).await?;
        Ok(report(&answer, glimpse))
    }
}

#[async_trait]
impl Eyes for AnthropicOnlooker {
    async fn look(&self, jpeg: &[u8], ask: &str) -> Result<String, ModelError> {
        let ask = Ask::about_a_picture(ask);
        let answer = self.ask(jpeg, ask.system, ask.text).await?;
        Ok(without_thinking(&answer).to_owned())
    }
}
