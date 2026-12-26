//! `llama-server` with VoxCPM2, which runs on Windows without Python or Docker.
//!
//! The model invents a voice from a description, a new one for every sentence.
//! So one clip is made first and kept, and every sentence is spoken in the
//! voice of that clip. No recording of a person is involved.
//!
//! With some seeds the model does not notice that the sentence is over and
//! babbles on. A sentence that uses up all its time is tried again.

use std::path::{Path, PathBuf};

use async_trait::async_trait;
use base64::{Engine, engine::general_purpose::STANDARD};
use loki_core::slots::{SpeakError, Speaker, Speech};
use serde::Deserialize;
use serde_json::json;
use sha2::{Digest, Sha256};
use tokio::{fs, sync::Mutex};

use super::{SpeechApi, VoiceDenoise};

const VOICES: &str = "voices";
/// Long enough to carry a voice, and part of the clip's identity.
const SAMPLE: &str = "你好，很高興認識你。今天想聊什麼都可以，慢慢說，我在聽。";
const DEFAULT_VOICE: &str = "年輕的聲音，台灣口音，語氣輕快俏皮，咬字清楚";
/// Tried in this order, so the same sentence sounds the same every time.
const SEEDS: [u32; 3] = [2, 3, 5];
/// The model makes sound in steps of this length.
const FRAME_SECS: f32 = 0.16;
/// Slower than anyone talks, plus a pause.
const UNITS_PER_SEC: f32 = 2.5;
const PAUSE_SECS: f32 = 2.0;
const MAX_VOICE_CHARS: usize = 200;

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LlamaCppSpeakerConfig {
    /// For example `http://127.0.0.1:8091/v1`.
    pub base_url: String,
    /// Only needed when one server offers several models.
    #[serde(default)]
    pub model: Option<String>,
    /// What the voice sounds like, in words.
    #[serde(default)]
    pub voice: Option<String>,
}

pub struct LlamaCppSpeaker {
    pub(crate) denoise: VoiceDenoise,
    api: SpeechApi,
    model: Option<String>,
    voice: String,
    clip_path: PathBuf,
    /// Base64, once it has been made or read.
    clip: Mutex<Option<String>>,
}

impl LlamaCppSpeaker {
    /// `voice` is the character's own, used when the config names none.
    pub fn new(
        config: LlamaCppSpeakerConfig,
        api_key: Option<String>,
        voice: Option<&str>,
        data_dir: &Path,
    ) -> Result<Self, String> {
        let voice = config
            .voice
            .as_deref()
            .into_iter()
            .chain(voice)
            .map(str::trim)
            .find(|text| !text.is_empty())
            .unwrap_or(DEFAULT_VOICE)
            // Parentheses mark where the description ends.
            .replace(['(', ')', '（', '）'], " ");
        if voice.chars().count() > MAX_VOICE_CHARS {
            return Err(format!("voice: at most {MAX_VOICE_CHARS} characters"));
        }
        let model = config.model.filter(|model| !model.trim().is_empty());
        let identity = [model.as_deref().unwrap_or_default(), &voice, SAMPLE].join("\n");
        let name = hex(&Sha256::digest(identity)[..8]);
        Ok(Self {
            // Only the bundled VoxCPM2 provider opts into this processing.
            denoise: VoiceDenoise::Off,
            api: SpeechApi::new(&config.base_url, api_key)?,
            model,
            voice,
            clip_path: data_dir.join(VOICES).join(format!("{name}.wav")),
            clip: Mutex::default(),
        })
    }

    /// `text` is what is heard, `line` what the model is given for it.
    async fn request(
        &self,
        text: &str,
        line: &str,
        clip: Option<&str>,
    ) -> Result<Vec<u8>, SpeakError> {
        let limit = longest(text);
        let mut audio = Vec::new();
        for seed in SEEDS {
            let mut body = json!({
                "input": line,
                "response_format": "wav",
                "seed": seed,
                "n_predict": (limit / FRAME_SECS).ceil() as u32,
            });
            if let Some(model) = &self.model {
                body["model"] = json!(model);
            }
            if let Some(clip) = clip {
                body["speaker_ref_b64"] = json!(clip);
            }
            audio = self.api.audio(&body).await?;
            let is_whole = wav_secs(&audio).is_none_or(|secs| secs < limit - 2.0 * FRAME_SECS);
            if is_whole {
                return Ok(audio);
            }
            tracing::debug!(seed, "the voice ran on");
        }
        // Cut off at the limit: the sentence, and a little noise after it.
        Ok(audio)
    }

    /// Sentences that arrive meanwhile wait here for the same clip.
    async fn clip(&self) -> Result<String, SpeakError> {
        let mut known = self.clip.lock().await;
        if let Some(clip) = &*known {
            return Ok(clip.clone());
        }
        let audio = match fs::read(&self.clip_path).await {
            Ok(audio) if !audio.is_empty() => audio,
            _ => {
                let line = format!("({}){SAMPLE}", self.voice);
                let audio = self.request(SAMPLE, &line, None).await?;
                if let Err(error) = self.keep(&audio).await {
                    tracing::warn!(%error, "the voice will be made again next time");
                }
                audio
            }
        };
        // Preserve the original file so changing strength is reversible.
        let clip = STANDARD.encode(self.denoise.apply(audio, true).await);
        *known = Some(clip.clone());
        Ok(clip)
    }

    async fn keep(&self, audio: &[u8]) -> std::io::Result<()> {
        if let Some(folder) = self.clip_path.parent() {
            fs::create_dir_all(folder).await?;
        }
        let draft = self.clip_path.with_extension("new");
        fs::write(&draft, audio).await?;
        fs::rename(&draft, &self.clip_path).await
    }
}

/// The most time a sentence can take, in seconds.
fn longest(text: &str) -> f32 {
    let units: f32 = text
        .chars()
        .map(|char| match char {
            // Read as a number, one digit is often two syllables.
            '0'..='9' => 2.0,
            'a'..='z' => 0.4,
            // Possibly spelled out.
            'A'..='Z' => 1.0,
            char if char.is_alphanumeric() => 1.0,
            _ => 0.2,
        })
        .sum();
    PAUSE_SECS + units / UNITS_PER_SEC
}

/// How long a WAV file plays, from the sizes in its header.
fn wav_secs(audio: &[u8]) -> Option<f32> {
    let bytes_per_sec = u32::from_le_bytes(audio.get(28..32)?.try_into().ok()?);
    let start = audio
        .windows(4)
        .take(4096)
        .position(|word| word == b"data")?
        + 8;
    (audio.starts_with(b"RIFF") && bytes_per_sec > 0)
        .then(|| audio.len().saturating_sub(start) as f32 / bytes_per_sec as f32)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[async_trait]
impl Speaker for LlamaCppSpeaker {
    async fn speak(&self, text: &str) -> Result<Speech, SpeakError> {
        let clip = self.clip().await?;
        // A sentence that opens with one would be taken for a description.
        let text = text.trim_start_matches(['(', '（', ' ']);
        let audio = self.request(text, text, Some(&clip)).await?;
        Ok(Speech {
            audio: self.denoise.apply(audio, false).await,
            media_type: "audio/wav".into(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_normal_sentence_fits_well_within_its_limit() {
        // Measured: this one takes 6.1 seconds, and 32 when the voice runs on.
        let limit = longest("欸，你回來啦！今天過得怎麼樣？要不要先休息一下，晚點再說？");
        assert!((9.0..16.0).contains(&limit), "{limit}");
    }

    #[test]
    fn reads_the_length_of_a_wav_file() {
        let mut wav = b"RIFF\0\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0".to_vec();
        wav.extend(100u32.to_le_bytes());
        wav.extend(200u32.to_le_bytes());
        wav.extend(b"\x02\0\x10\0data\0\0\0\0");
        wav.extend([0; 300]);
        assert_eq!(wav_secs(&wav), Some(1.5));
        assert_eq!(wav_secs(b"clip"), None);
    }
}
