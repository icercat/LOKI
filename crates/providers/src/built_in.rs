//! Voice, hearing and memory from the helpers that Loki fetches and runs itself.

use std::{path::Path, sync::Arc, time::Duration};

use async_trait::async_trait;
use loki_core::slots::{
    EmbedError, Embedder, HearError, Purpose, Recording, SpeakError, Speaker, Speech, Transcriber,
};
use loki_helpers::{Job, Running, running};
use serde::Deserialize;
use tokio::{
    sync::{Mutex, MutexGuard},
    task::JoinHandle,
};

use crate::{
    LlamaCppSpeaker, LlamaCppSpeakerConfig, OpenAiEmbedder, OpenAiEmbedderConfig,
    OpenAiTranscriber, OpenAiTranscriberConfig,
};

/// Its name says what it expects before a question.
const EMBEDDING_MODEL: &str = "snowflake-arctic-embed-l-v2.0";
/// Characters it reads of a text at most: each takes a token or less, and it
/// has room for 2048.
const MOST_READ: usize = 1_900;

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BuiltInSpeakerConfig {
    /// What the voice sounds like, in words.
    #[serde(default)]
    pub voice: Option<String>,
    #[serde(default)]
    pub denoise: crate::VoiceDenoise,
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

// The single local voice server has one synthesis slot, shared by previews
// and normal replies. Its idle task also keeps preview-only helpers alive.
const VOICE_IDLE: Duration = Duration::from_secs(300);
static VOICE_TIMER: Mutex<Option<IdleVoice>> = Mutex::const_new(None);

struct IdleVoice {
    task: JoinHandle<()>,
    helper: Arc<Running>,
}

// Cancellation (including a synthesis timeout) must also start the idle clock.
struct VoiceUse<'a> {
    timer: MutexGuard<'static, Option<IdleVoice>>,
    helper: &'a Arc<Running>,
}

impl<'a> VoiceUse<'a> {
    async fn acquire(helper: &'a Arc<Running>) -> Self {
        let mut timer = VOICE_TIMER.lock().await;
        if let Some(idle) = timer.take() {
            idle.task.abort();
        }
        Self { timer, helper }
    }
}

impl Drop for VoiceUse<'_> {
    fn drop(&mut self) {
        let deadline = tokio::time::Instant::now() + VOICE_IDLE;
        let task = tokio::spawn(async move {
            tokio::time::sleep_until(deadline).await;
            let mut timer = VOICE_TIMER.lock().await;
            if let Some(idle) = timer.take() {
                idle.helper.stop().await;
            }
        });
        *self.timer = Some(IdleVoice {
            task,
            helper: self.helper.clone(),
        });
    }
}

pub struct BuiltInSpeaker {
    helper: Arc<Running>,
    speaker: LlamaCppSpeaker,
}

impl BuiltInSpeaker {
    pub async fn stop_local_voice() {
        let mut timer = VOICE_TIMER.lock().await;
        if let Some(idle) = timer.take() {
            idle.task.abort();
            idle.helper.stop().await;
        }
    }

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
        let mut speaker = LlamaCppSpeaker::new(service, key, character, data_dir)?;
        speaker.denoise = config.denoise;
        Ok(Self { helper, speaker })
    }
}

#[async_trait]
impl Speaker for BuiltInSpeaker {
    async fn speak(&self, text: &str) -> Result<Speech, SpeakError> {
        let _usage = VoiceUse::acquire(&self.helper).await;
        let ready = self.helper.ready().await;
        ready.map_err(|error| SpeakError(error.to_string()))?;
        self.speaker.speak(text).await
    }

    async fn warm_up(&self) {
        let _usage = VoiceUse::acquire(&self.helper).await;
        if let Err(problem) = self.helper.ready().await {
            tracing::warn!(%problem, "the voice did not start");
        }
    }

    async fn rest(&self) {
        Self::stop_local_voice().await;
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

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BuiltInEmbedderConfig {
    /// From 0 to 1; memories less similar than this are left out.
    #[serde(default)]
    pub min_score: Option<f32>,
}

pub struct BuiltInEmbedder {
    helper: Arc<Running>,
    embedder: OpenAiEmbedder,
}

impl BuiltInEmbedder {
    pub fn new(config: BuiltInEmbedderConfig) -> Result<Self, String> {
        let helper = running(Job::Memory).map_err(|error| error.to_string())?;
        let service = OpenAiEmbedderConfig {
            base_url: helper.base_url(),
            model: EMBEDDING_MODEL.into(),
            api_key_env: None,
            query_prefix: None,
            document_prefix: None,
            min_score: config.min_score,
        };
        let embedder = OpenAiEmbedder::new(service, Some(helper.key().to_owned()))?;
        Ok(Self { helper, embedder })
    }
}

/// The start of a text says what it is about; more than fits is refused.
fn readable(text: &str) -> &str {
    let end = text.char_indices().nth(MOST_READ);
    end.map_or(text, |(end, _)| &text[..end])
}

#[async_trait]
impl Embedder for BuiltInEmbedder {
    fn id(&self) -> String {
        self.embedder.id()
    }

    fn min_score(&self) -> f32 {
        self.embedder.min_score()
    }

    async fn embed(&self, texts: &[String], purpose: Purpose) -> Result<Vec<Vec<f32>>, EmbedError> {
        let ready = self.helper.ready().await;
        ready.map_err(|error| EmbedError(error.to_string()))?;
        let texts: Vec<_> = texts.iter().map(|text| readable(text).to_owned()).collect();
        self.embedder.embed(&texts, purpose).await
    }

    async fn warm_up(&self) {
        if let Err(problem) = self.helper.ready().await {
            tracing::warn!(%problem, "the memory did not start");
        }
    }

    async fn rest(&self) {
        self.helper.stop().await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn previews_share_the_voice_until_idle() {
        let Ok(first) = running(Job::Voice) else {
            // The bundled voice is platform-specific.
            return;
        };
        let weak = Arc::downgrade(&first);
        drop(VoiceUse::acquire(&first).await);
        drop(first);
        tokio::time::advance(VOICE_IDLE - Duration::from_secs(1)).await;
        let preview = weak.upgrade().expect("preview stays warm");
        let usage = VoiceUse::acquire(&preview).await;
        tokio::time::advance(VOICE_IDLE).await;
        drop(usage);
        drop(preview);
        tokio::time::advance(VOICE_IDLE - Duration::from_secs(1)).await;
        tokio::task::yield_now().await;
        assert!(weak.upgrade().is_some());
        tokio::time::advance(Duration::from_secs(2)).await;
        tokio::task::yield_now().await;
        assert!(weak.upgrade().is_none());

        let helper = running(Job::Voice).unwrap();
        let weak = Arc::downgrade(&helper);
        drop(VoiceUse::acquire(&helper).await);
        drop(helper);
        BuiltInSpeaker::stop_local_voice().await;
        assert!(weak.upgrade().is_none());
    }

    #[test]
    fn a_long_text_is_read_from_its_start() {
        assert_eq!(readable("短"), "短");
        assert_eq!(readable(&"字".repeat(5_000)).chars().count(), 1_900);
        assert_eq!(readable(&"a".repeat(1_900)).len(), 1_900);
    }
}
