//! Any service with the OpenAI transcription API.

use std::time::Duration;

use async_trait::async_trait;
use ferrous_opencc::{OpenCC, config::BuiltinConfig};
use loki_core::slots::{HearError, ModelError, Recording, Transcriber};
use reqwest::{
    Client,
    multipart::{Form, Part},
};
use serde::Deserialize;

use crate::openai::{authorized, checked, checked_base_url, client, sending_failed};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
/// A minute of talking on a slow processor.
const TIMEOUT: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OpenAiTranscriberConfig {
    /// Up to and including the version, for example `http://127.0.0.1:8092/v1`.
    pub base_url: String,
    /// A service with a single model ignores this.
    #[serde(default = "default_model")]
    pub model: String,
    /// Left to the service when missing. Short recordings do better with it.
    #[serde(default)]
    pub language: Option<String>,
    /// Writes Chinese the way it is written in Taiwan, whatever the model prefers.
    #[serde(default = "default_traditional")]
    pub traditional: bool,
    /// The name of an environment variable, never the key itself.
    #[serde(default)]
    pub api_key_env: Option<String>,
}

fn default_model() -> String {
    "default".into()
}
fn default_traditional() -> bool {
    true
}

pub struct OpenAiTranscriber {
    client: Client,
    endpoint: String,
    api_key: Option<String>,
    config: OpenAiTranscriberConfig,
    script: Script,
}

/// How a transcript is written down.
pub(crate) struct Script(Option<OpenCC>);

impl Script {
    /// `traditional`: Chinese the way it is written in Taiwan.
    pub fn new(traditional: bool) -> Result<Self, String> {
        traditional
            .then(|| OpenCC::from_config(BuiltinConfig::S2twp))
            .transpose()
            .map(Self)
            .map_err(|error| format!("traditional: {error}"))
    }

    pub fn write(&self, heard: &str) -> String {
        let text = heard.trim();
        // Kana means Japanese, which writes some of these letters its own way.
        let is_japanese = text.contains(|c| matches!(c, '\u{3041}'..='\u{30FA}'));
        match &self.0 {
            // The formal letter it picks is rare in everyday writing.
            Some(converter) if !is_japanese => converter.convert(text).replace('臺', "台"),
            _ => text.to_owned(),
        }
    }
}

pub(crate) fn recording_part(recording: &Recording) -> Result<Part, String> {
    // Services tell the format by the name of the file.
    let ending = recording.media_type.rsplit('/').next().unwrap_or("wav");
    Part::bytes(recording.audio.clone())
        .file_name(format!("speech.{ending}"))
        .mime_str(&recording.media_type)
        .map_err(|error| error.to_string())
}

#[derive(Deserialize)]
struct Answer {
    text: String,
}

fn failed(error: ModelError) -> HearError {
    HearError(error.to_string())
}

impl OpenAiTranscriber {
    pub fn new(config: OpenAiTranscriberConfig, api_key: Option<String>) -> Result<Self, String> {
        let script = Script::new(config.traditional)?;
        Ok(Self {
            client: client(&config.base_url, CONNECT_TIMEOUT)?,
            endpoint: format!(
                "{}/audio/transcriptions",
                checked_base_url(&config.base_url)?
            ),
            api_key: api_key.filter(|key| !key.is_empty()),
            config,
            script,
        })
    }

    fn form(&self, recording: &Recording) -> Result<Form, HearError> {
        let file = recording_part(recording).map_err(HearError)?;
        let form = Form::new()
            .part("file", file)
            .text("model", self.config.model.clone())
            .text("response_format", "json");
        Ok(match &self.config.language {
            Some(language) => form.text("language", language.clone()),
            None => form,
        })
    }
}

#[async_trait]
impl Transcriber for OpenAiTranscriber {
    async fn transcribe(&self, recording: Recording) -> Result<String, HearError> {
        let request = self
            .client
            .post(&self.endpoint)
            .timeout(TIMEOUT)
            .multipart(self.form(&recording)?);
        let response = authorized(request, self.api_key.as_deref())
            .send()
            .await
            .map_err(|error| failed(sending_failed(&error)))?;
        let answer: Answer = checked(response)
            .await
            .map_err(failed)?
            .json()
            .await
            .map_err(|_| HearError("the service sent no transcript".into()))?;
        Ok(self.script.write(&answer.text))
    }
}
