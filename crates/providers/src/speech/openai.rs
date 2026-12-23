//! Any service with the OpenAI speech API and voices it names itself.

use async_trait::async_trait;
use loki_core::slots::{SpeakError, Speaker, Speech};
use serde::Deserialize;
use serde_json::json;
use toml::Table;

use super::SpeechApi;

const FORMATS: [(&str, &str); 4] = [
    ("wav", "audio/wav"),
    ("mp3", "audio/mpeg"),
    ("flac", "audio/flac"),
    ("aac", "audio/aac"),
];

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OpenAiSpeakerConfig {
    /// Up to and including the version, for example `http://127.0.0.1:8091/v1`.
    pub base_url: String,
    pub model: String,
    pub voice: String,
    /// The name of an environment variable, never the key itself.
    #[serde(default)]
    pub api_key_env: Option<String>,
    #[serde(default = "default_format")]
    pub format: String,
    /// Sent along as is, because services name their own settings differently.
    #[serde(default)]
    pub extra: Table,
}

fn default_format() -> String {
    "wav".into()
}

pub struct OpenAiSpeaker {
    api: SpeechApi,
    media_type: &'static str,
    config: OpenAiSpeakerConfig,
}

impl OpenAiSpeaker {
    pub fn new(config: OpenAiSpeakerConfig, api_key: Option<String>) -> Result<Self, String> {
        for (name, value) in [("model", &config.model), ("voice", &config.voice)] {
            if value.trim().is_empty() {
                return Err(format!("{name}: must not be empty"));
            }
        }
        let media_type = FORMATS
            .iter()
            .find(|(name, _)| *name == config.format)
            .map(|(_, media_type)| *media_type)
            .ok_or("format: must be wav, mp3, flac or aac")?;
        Ok(Self {
            api: SpeechApi::new(&config.base_url, api_key)?,
            media_type,
            config,
        })
    }
}

#[async_trait]
impl Speaker for OpenAiSpeaker {
    async fn speak(&self, text: &str) -> Result<Speech, SpeakError> {
        let mut body = json!(self.config.extra);
        body["model"] = json!(self.config.model);
        body["voice"] = json!(self.config.voice);
        body["input"] = json!(text);
        body["response_format"] = json!(self.config.format);
        Ok(Speech {
            audio: self.api.audio(&body).await?,
            media_type: self.media_type.into(),
        })
    }
}
