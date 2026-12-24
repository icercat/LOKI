//! Voice and hearing from the helpers that Loki fetches and runs itself.

use std::{path::Path, sync::Arc};

use async_trait::async_trait;
use loki_core::slots::{HearError, Recording, SpeakError, Speaker, Speech, Transcriber};
use loki_helpers::{Job, Running, running};
use serde::Deserialize;

use crate::{LlamaCppSpeaker, LlamaCppSpeakerConfig, OpenAiTranscriber, OpenAiTranscriberConfig};

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BuiltInSpeakerConfig {
    /// What the voice sounds like, in words.
    #[serde(default)]
    pub voice: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BuiltInTranscriberConfig {
    #[serde(default)]
    pub language: Option<String>,
    /// Writes Chinese the way it is written in Taiwan.
    #[serde(default)]
    pub traditional: Option<bool>,
}

pub struct BuiltInSpeaker {
    helper: Arc<Running>,
    speaker: LlamaCppSpeaker,
}

impl BuiltInSpeaker {
    pub fn new(
        config: BuiltInSpeakerConfig,
        character: Option<&str>,
        data_dir: &Path,
    ) -> Result<Self, String> {
        let helper = running(Job::Voice).map_err(|error| error.to_string())?;
        let service = LlamaCppSpeakerConfig {
            base_url: helper.base_url(),
            model: None,
            voice: config.voice,
        };
        let key = Some(helper.key().to_owned());
        let speaker = LlamaCppSpeaker::new(service, key, character, data_dir)?;
        Ok(Self { helper, speaker })
    }
}

#[async_trait]
impl Speaker for BuiltInSpeaker {
    async fn speak(&self, text: &str) -> Result<Speech, SpeakError> {
        let ready = self.helper.ready().await;
        ready.map_err(|error| SpeakError(error.to_string()))?;
        self.speaker.speak(text).await
    }

    async fn warm_up(&self) {
        if let Err(problem) = self.helper.ready().await {
            tracing::warn!(%problem, "the voice did not start");
        }
    }

    async fn rest(&self) {
        self.helper.stop().await;
    }
}

pub struct BuiltInTranscriber {
    helper: Arc<Running>,
    transcriber: OpenAiTranscriber,
}

impl BuiltInTranscriber {
    pub fn new(config: BuiltInTranscriberConfig) -> Result<Self, String> {
        let helper = running(Job::Hearing).map_err(|error| error.to_string())?;
        let service = OpenAiTranscriberConfig {
            base_url: helper.base_url(),
            model: "default".into(),
            language: config.language,
            traditional: config.traditional.unwrap_or(true),
            api_key_env: None,
        };
        let transcriber = OpenAiTranscriber::new(service, Some(helper.key().to_owned()))?;
        Ok(Self {
            helper,
            transcriber,
        })
    }
}

#[async_trait]
impl Transcriber for BuiltInTranscriber {
    async fn transcribe(&self, recording: Recording) -> Result<String, HearError> {
        let ready = self.helper.ready().await;
        ready.map_err(|error| HearError(error.to_string()))?;
        self.transcriber.transcribe(recording).await
    }

    async fn warm_up(&self) {
        if let Err(problem) = self.helper.ready().await {
            tracing::warn!(%problem, "the hearing did not start");
        }
    }

    async fn rest(&self) {
        self.helper.stop().await;
    }
}
