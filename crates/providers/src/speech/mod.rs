//! Adapters that read text aloud.

mod denoise;
mod llama_cpp;
mod openai;

use std::time::Duration;

use futures::StreamExt;
use loki_core::slots::{ModelError, SpeakError};
use reqwest::{Client, header::CONTENT_TYPE};
use serde_json::Value;

use crate::openai::{authorized, checked, checked_base_url, client, describe, sending_failed};

pub use denoise::VoiceDenoise;
pub use llama_cpp::{LlamaCppSpeaker, LlamaCppSpeakerConfig};
pub use openai::{OpenAiSpeaker, OpenAiSpeakerConfig};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const TIMEOUT: Duration = Duration::from_secs(60);
/// Minutes of speech, far more than a sentence needs.
const MAX_AUDIO_BYTES: usize = 16 * 1024 * 1024;

/// The `/audio/speech` address both kinds of service answer on.
struct SpeechApi {
    client: Client,
    endpoint: String,
    api_key: Option<String>,
}

fn failed(error: ModelError) -> SpeakError {
    SpeakError(error.to_string())
}

impl SpeechApi {
    fn new(base_url: &str, api_key: Option<String>) -> Result<Self, String> {
        Ok(Self {
            client: client(base_url, CONNECT_TIMEOUT)?,
            endpoint: format!("{}/audio/speech", checked_base_url(base_url)?),
            api_key: api_key.filter(|key| !key.is_empty()),
        })
    }

    async fn audio(&self, body: &Value) -> Result<Vec<u8>, SpeakError> {
        let request = self.client.post(&self.endpoint).timeout(TIMEOUT).json(body);
        let response = authorized(request, self.api_key.as_deref())
            .send()
            .await
            .map_err(|error| failed(sending_failed(&error)))?;
        let response = checked(response).await.map_err(failed)?;
        // Some services report a problem with status 200 and a JSON body.
        let kind = response
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .unwrap_or_default();
        if kind.starts_with("application/json") || kind.starts_with("text/") {
            return Err(SpeakError(format!("the service sent {kind}, not audio")));
        }
        let mut audio = Vec::new();
        let mut stream = response.bytes_stream();
        while let Some(piece) = stream.next().await {
            audio.extend_from_slice(&piece.map_err(|error| SpeakError(describe(&error)))?);
            if audio.len() > MAX_AUDIO_BYTES {
                return Err(SpeakError("the service sent too much audio".into()));
            }
        }
        if audio.is_empty() {
            return Err(SpeakError("the service sent no audio".into()));
        }
        Ok(audio)
    }
}
