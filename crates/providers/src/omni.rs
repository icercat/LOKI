//! Local preview endpoints. Neither a configured proxy nor a redirect may
//! receive a recording, image, playback identifier, or narration.

use std::{io::Cursor, time::Duration};

use base64::{Engine as _, engine::general_purpose::STANDARD};
use image::{ImageFormat, ImageReader};
use loki_core::slots::OmniInput;
use reqwest::{Client, StatusCode, redirect::Policy};
use serde_json::{Value, json};

pub(crate) const BASE_URL: &str = "http://127.0.0.1:18094/v1";
pub(crate) const MODEL: &str = "Qwen/Qwen2.5-Omni-3B";
const JAPANESE_URL: &str = "http://127.0.0.1:18093/v1/audio/speech";
pub const MAX_AUDIO_BYTES: usize = 2 * 1024 * 1024;
const MAX_IMAGE_BYTES: usize = 2 * 1024 * 1024;
const MAX_PCM_BYTES: usize = 60 * 16_000 * 2;

/// Validate before reserving a place in the engine's in-memory queue.
pub fn validate(input: &OmniInput) -> Result<(), &'static str> {
    if let Some(audio) = &input.audio
        && !decoded(audio, MAX_AUDIO_BYTES).is_some_and(|bytes| recording(&bytes))
    {
        return Err("錄音須為 60 秒內的 16 kHz 單聲道 PCM16 WAV。");
    }
    if let Some(image) = &input.image
        && !decoded(image, MAX_IMAGE_BYTES).is_some_and(|bytes| picture(&bytes))
    {
        return Err("圖片須為 2 MiB 以內的 JPEG 或 PNG。");
    }
    Ok(())
}

fn decoded(encoded: &str, limit: usize) -> Option<Vec<u8>> {
    if encoded.is_empty() || encoded.len() > limit.div_ceil(3) * 4 {
        return None;
    }
    STANDARD
        .decode(encoded)
        .ok()
        .filter(|bytes| bytes.len() <= limit)
}

fn picture(bytes: &[u8]) -> bool {
    let Ok(format @ (ImageFormat::Jpeg | ImageFormat::Png)) = image::guess_format(bytes) else {
        return false;
    };
    ImageReader::with_format(Cursor::new(bytes), format)
        .into_dimensions()
        .is_ok_and(|(width, height)| width != 0 && height != 0)
}

fn recording(bytes: &[u8]) -> bool {
    if bytes.len() < 44
        || &bytes[..4] != b"RIFF"
        || &bytes[8..12] != b"WAVE"
        || bytes[4..8] != ((bytes.len() - 8) as u32).to_le_bytes()
    {
        return false;
    }
    // PCM, one channel, 16 kHz, 32,000 bytes/s, 2-byte frames, 16 bits.
    const PCM: [u8; 16] = [1, 0, 1, 0, 0x80, 0x3e, 0, 0, 0, 0x7d, 0, 0, 2, 0, 16, 0];
    let (mut format, mut data) = (false, false);
    let mut chunks = &bytes[12..];
    while !chunks.is_empty() {
        let Some((header, rest)) = chunks.split_at_checked(8) else {
            return false;
        };
        let len = u32::from_le_bytes(header[4..8].try_into().unwrap()) as usize;
        if len > rest.len() {
            return false;
        }
        match &header[..4] {
            b"fmt " => {
                if format || !rest[..len].starts_with(&PCM) {
                    return false;
                }
                format = true;
            }
            b"data" => {
                if !format || data || len == 0 || len > MAX_PCM_BYTES || !len.is_multiple_of(2) {
                    return false;
                }
                data = true;
            }
            _ => {}
        }
        let Some(next) = rest.get(len + len % 2..) else {
            return false;
        };
        chunks = next;
    }
    data
}

pub(crate) fn client(connect_timeout: Duration) -> Result<Client, reqwest::Error> {
    Client::builder()
        .no_proxy()
        .redirect(Policy::none())
        .connect_timeout(connect_timeout)
        .build()
}

#[derive(Debug, PartialEq, Eq)]
pub enum AudioError {
    Expired,
    Unavailable,
    Invalid,
}

pub async fn audio(turn_id: &str) -> Result<Vec<u8>, AudioError> {
    wav(
        &format!("{BASE_URL}/omni/audio"),
        json!({"turn_id": turn_id}),
    )
    .await
}

pub async fn japanese(text: &str) -> Result<Vec<u8>, AudioError> {
    let body = json!({
        "model": "Qwen/Qwen3-TTS-12Hz-0.6B-CustomVoice",
        "voice": "Vivian",
        "response_format": "wav",
        "language": "Japanese",
        "input": text,
    });
    wav(JAPANESE_URL, body).await
}

async fn wav(url: &str, body: Value) -> Result<Vec<u8>, AudioError> {
    let mut response = client(Duration::from_secs(5))
        .map_err(|_| AudioError::Unavailable)?
        .post(url)
        .timeout(Duration::from_secs(60))
        .json(&body)
        .send()
        .await
        .map_err(|_| AudioError::Unavailable)?;
    if response.status() == StatusCode::NOT_FOUND && url != JAPANESE_URL {
        return Err(AudioError::Expired);
    }
    if response.status() != StatusCode::OK {
        return Err(AudioError::Unavailable);
    }
    if response
        .content_length()
        .is_some_and(|len| len > MAX_AUDIO_BYTES as u64)
    {
        return Err(AudioError::Invalid);
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| AudioError::Unavailable)?
    {
        if chunk.len() > MAX_AUDIO_BYTES - bytes.len() {
            return Err(AudioError::Invalid);
        }
        bytes.extend_from_slice(&chunk);
    }
    if bytes.len() <= 44 || &bytes[..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err(AudioError::Invalid);
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pcm(samples: usize) -> Vec<u8> {
        let bytes = (2 * samples) as u32;
        let mut wav = b"RIFF".to_vec();
        wav.extend((36 + bytes).to_le_bytes());
        wav.extend(b"WAVEfmt ");
        wav.extend(16_u32.to_le_bytes());
        wav.extend(1_u16.to_le_bytes());
        wav.extend(1_u16.to_le_bytes());
        wav.extend(16_000_u32.to_le_bytes());
        wav.extend(32_000_u32.to_le_bytes());
        wav.extend(2_u16.to_le_bytes());
        wav.extend(16_u16.to_le_bytes());
        wav.extend(b"data");
        wav.extend(bytes.to_le_bytes());
        wav.resize(44 + bytes as usize, 0);
        wav
    }

    #[test]
    fn only_complete_mono_pcm16_within_sixty_seconds() {
        assert!(recording(&pcm(60 * 16_000)));
        assert!(!recording(&pcm(60 * 16_000 + 1)));
        assert!(!recording(&pcm(0)));
        for offset in [0, 4, 8, 20, 22, 24, 28, 32, 34, 40] {
            let mut wav = pcm(2);
            wav[offset] ^= 1;
            assert!(!recording(&wav));
        }
    }

    #[test]
    fn combined_media_requires_bare_base64_and_bounded_images() {
        let mut input = OmniInput {
            audio: Some(STANDARD.encode(pcm(1))),
            image: None,
            speak: true,
        };
        for format in [ImageFormat::Jpeg, ImageFormat::Png] {
            let mut bytes = Cursor::new(Vec::new());
            image::DynamicImage::new_rgb8(2, 2)
                .write_to(&mut bytes, format)
                .unwrap();
            input.image = Some(STANDARD.encode(bytes.into_inner()));
            assert!(validate(&input).is_ok());
        }
        for encoded in [
            "data:image/png;base64,YQ==".into(),
            STANDARD.encode(b"GIF89a"),
            STANDARD.encode(vec![0; MAX_IMAGE_BYTES + 1]),
        ] {
            input.image = Some(encoded);
            assert!(validate(&input).is_err());
        }
    }

    #[tokio::test]
    async fn playback_rejects_redirects_expiry_and_oversize_wav() {
        use wiremock::{
            Mock, MockServer, ResponseTemplate,
            matchers::{method, path},
        };

        let server = MockServer::start().await;
        for (route, response) in [
            (
                "/ok",
                ResponseTemplate::new(200).set_body_raw(pcm(1), "audio/wav"),
            ),
            ("/expired", ResponseTemplate::new(404)),
            (
                "/redirect",
                ResponseTemplate::new(307).insert_header("location", "/ok"),
            ),
            (
                "/large",
                ResponseTemplate::new(200).set_body_raw(pcm(MAX_AUDIO_BYTES / 2), "audio/wav"),
            ),
        ] {
            Mock::given(method("POST"))
                .and(path(route))
                .respond_with(response)
                .mount(&server)
                .await;
        }
        for (route, expected) in [
            ("ok", Ok(pcm(1))),
            ("expired", Err(AudioError::Expired)),
            ("redirect", Err(AudioError::Unavailable)),
            ("large", Err(AudioError::Invalid)),
        ] {
            let url = format!("{}/{route}", server.uri());
            assert_eq!(wav(&url, json!({"turn_id":"a"})).await, expected);
        }
    }
}
