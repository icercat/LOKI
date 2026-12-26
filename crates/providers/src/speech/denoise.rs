//! Local speech cleanup for the 48 kHz mono PCM16 WAVs returned by VoxCPM2.
use nnnoiseless::DenoiseState;
use serde::{Deserialize, Serialize};

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum VoiceDenoise {
    Off,
    #[default]
    Balanced,
    Strong,
}

impl VoiceDenoise {
    pub(super) async fn apply(self, audio: Vec<u8>, reference: bool) -> Vec<u8> {
        if self == Self::Off || !supported(&audio) {
            return audio;
        }
        // The reference affects every subsequent sentence. Treat it more
        // gently than playback and never write this processed copy to disk.
        let mix = match (self, reference) {
            (Self::Balanced, true) => 0.55,
            (Self::Balanced, false) => 0.80,
            (Self::Strong, true) => 0.80,
            (Self::Strong, false) => 0.96,
            (Self::Off, _) => return audio,
        };
        let mut filtered = audio.clone();
        let Ok(mut filtered) = tokio::task::spawn_blocking(move || {
            clean_pcm(&mut filtered[44..], mix);
            // Keep breath and pacing cues in the voice reference.
            if !reference {
                soften_pauses(&mut filtered[44..], self == Self::Strong);
            }
            filtered
        })
        .await
        else {
            return audio;
        };
        // A whispered syllable can be classified as noise. Restore some dry
        // signal in unusually quiet, dynamic clips if the voice lost >3 dB.
        preserve_soft_speech(&audio[44..], &mut filtered[44..]);
        filtered
    }
}

fn preserve_soft_speech(input: &[u8], output: &mut [u8]) {
    let sample = |b: &[u8]| i64::from(i16::from_le_bytes([b[0], b[1]]));
    let mut power = 0;
    let mut peak = 0;
    for b in input.chunks_exact(2) {
        let v = sample(b);
        power += v * v;
        peak = peak.max(v.abs());
    }
    let count = (input.len() / 2) as i64;
    if power == 0 || power > 400 * 400 * count || peak * peak * count < 25 * power {
        return;
    }
    let cleaned: i64 = output.chunks_exact(2).map(|b| sample(b).pow(2)).sum();
    if 2 * cleaned < power {
        for (a, b) in input.chunks_exact(2).zip(output.chunks_exact_mut(2)) {
            let value = ((sample(a) + sample(b)) / 2) as i16;
            b.copy_from_slice(&value.to_le_bytes());
        }
    }
}

// A soft downward expander catches low-level noise that the model treats as
// silence. The reference level follows each clip, including quiet characters.
// Interpolate every gain change, open ahead of consonants and decay gradually.
fn soften_pauses(pcm: &mut [u8], strong: bool) {
    const FRAME: usize = DenoiseState::FRAME_SIZE * 2;
    let mut levels: Vec<f32> = pcm
        .chunks(FRAME)
        .map(|frame| {
            let power: f32 = frame
                .chunks_exact(2)
                .map(|b| f32::from(i16::from_le_bytes([b[0], b[1]])).powi(2))
                .sum();
            (power / (frame.len() / 2) as f32).sqrt()
        })
        .collect();
    if levels.len() < 10 {
        return;
    }
    let mut sorted = levels.clone();
    let at = sorted.len() * 9 / 10;
    let speech = *sorted.select_nth_unstable_by(at, f32::total_cmp).1;
    if speech < 1.0 {
        return;
    }
    let (threshold, floor) = if strong { (0.19, 0.08) } else { (0.13, 0.24) };
    let mut gain = 0.0_f32;
    for level in &mut levels {
        let target = (*level / (speech * threshold)).clamp(floor, 1.0);
        gain = target.max(gain * 0.85);
        *level = gain;
    }
    for i in (1..levels.len()).rev() {
        levels[i - 1] = levels[i - 1].max(levels[i] * 0.74);
    }
    let mut previous = levels[0];
    for (i, frame) in pcm.chunks_mut(FRAME).enumerate() {
        let gain = levels[i].max(*levels.get(i + 1).unwrap_or(&levels[i]));
        let step = (gain - previous) / (frame.len() / 2) as f32;
        for (j, b) in frame.chunks_exact_mut(2).enumerate() {
            let sample = f32::from(i16::from_le_bytes([b[0], b[1]]));
            let value = sample * (previous + step * (j + 1) as f32);
            b.copy_from_slice(&(value.round() as i16).to_le_bytes());
        }
        previous = gain;
    }
}

// Only the fixed header actually produced by the bundled helper. Unknown
// codecs, extra chunks and incomplete audio must never be interpreted as PCM.
fn supported(audio: &[u8]) -> bool {
    (44 + DenoiseState::FRAME_SIZE * 2..=super::MAX_AUDIO_BYTES).contains(&audio.len())
        && audio.len().is_multiple_of(2)
        && &audio[..4] == b"RIFF"
        && audio[4..8] == ((audio.len() - 8) as u32).to_le_bytes()
        && &audio[8..24] == b"WAVEfmt \x10\0\0\0\x01\0\x01\0"
        && audio[24..28] == 48_000u32.to_le_bytes()
        && audio[28..32] == 96_000u32.to_le_bytes()
        && &audio[32..40] == b"\x02\0\x10\0data"
        && audio[40..44] == ((audio.len() - 44) as u32).to_le_bytes()
}

fn clean_pcm(pcm: &mut [u8], mix: f32) {
    const N: usize = DenoiseState::FRAME_SIZE;
    let mut state = DenoiseState::new();
    let mut input = [0.0; N];
    let mut output = [0.0; N];
    // The output lags the input by one frame. Flush with silence to retain
    // the last syllable and mix the dry signal from the matching frame.
    for i in 0..=pcm.len().div_ceil(N * 2) {
        let at = (i * N * 2).min(pcm.len());
        input.fill(0.0);
        for (sample, bytes) in input.iter_mut().zip(pcm[at..].chunks_exact(2)) {
            *sample = f32::from(i16::from_le_bytes([bytes[0], bytes[1]]));
        }
        state.process_frame(&mut output, &input);
        if i == 0 {
            continue;
        }
        let prev = (i - 1) * N * 2;
        for (bytes, wet) in pcm[prev..at].chunks_exact_mut(2).zip(output.iter()) {
            let dry = f32::from(i16::from_le_bytes([bytes[0], bytes[1]]));
            let value = if wet.is_finite() {
                dry + (wet - dry) * mix
            } else {
                dry
            };
            bytes.copy_from_slice(&(value.round() as i16).to_le_bytes());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wav(count: usize) -> Vec<u8> {
        let mut audio = Vec::from(*b"RIFF");
        audio.extend((36 + count as u32 * 2).to_le_bytes());
        audio.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
        audio.extend(48_000u32.to_le_bytes());
        audio.extend(96_000u32.to_le_bytes());
        audio.extend(b"\x02\0\x10\0data");
        audio.extend((count as u32 * 2).to_le_bytes());
        let mut noise = 31u32;
        for _ in 0..count {
            noise = noise.wrapping_mul(1664525).wrapping_add(1013904223);
            audio.extend(((noise as i32 >> 21) as i16).to_le_bytes());
        }
        audio
    }

    #[tokio::test]
    async fn skips_unknown_wav_and_bypasses_processing_when_off() {
        let original = wav(4_800);
        assert_eq!(
            VoiceDenoise::Off.apply(original.clone(), false).await,
            original
        );
        for i in [0, 4, 20, 22, 24, 28, 34, 36, 40] {
            let mut other = original.clone();
            other[i] ^= 1;
            assert_eq!(
                VoiceDenoise::Strong.apply(other.clone(), false).await,
                other
            );
        }
        for len in 0..=44 {
            assert!(!supported(&original[..len]));
        }
    }

    #[test]
    fn low_level_speech_keeps_a_dry_component_if_overfiltered() {
        let mut original = vec![0; 9600];
        original[200..202].copy_from_slice(&1200i16.to_le_bytes());
        let mut output = vec![0; original.len()];
        preserve_soft_speech(&original, &mut output);
        assert_eq!(&output[200..202], &600i16.to_le_bytes());
    }

    #[test]
    fn pauses_are_quieter_but_spoken_edges_and_length_survive() {
        let mut pcm = vec![0u8; 96_000];
        for (i, pair) in pcm.chunks_exact_mut(2).enumerate() {
            let sample: i16 = if (9_600..38_400).contains(&i) {
                10
            } else {
                5000
            };
            pair.copy_from_slice(&sample.to_le_bytes());
        }
        let original = pcm.clone();
        soften_pauses(&mut pcm, false);
        assert_eq!(&pcm[..19_200], &original[..19_200]);
        assert_eq!(&pcm[76_800..], &original[76_800..]);
        assert!((1..=3).contains(&i16::from_le_bytes([pcm[48_000], pcm[48_001]])));
    }

    #[tokio::test]
    async fn reduces_steady_noise_keeps_headers_and_flushes_a_partial_tail() {
        let mut original = wav(48_017);
        let last = original.len() - 2;
        original[last..].copy_from_slice(&16_000i16.to_le_bytes());
        let power = |audio: &[u8]| -> i64 {
            audio[48_044..94_044]
                .chunks_exact(2)
                .map(|b| i64::from(i16::from_le_bytes([b[0], b[1]])).pow(2))
                .sum()
        };
        let mut previous = power(&original);
        for (level, reference) in [
            (VoiceDenoise::Balanced, true),
            (VoiceDenoise::Balanced, false),
            (VoiceDenoise::Strong, false),
        ] {
            let filtered = level.apply(original.clone(), reference).await;
            assert_eq!(&filtered[..44], &original[..44]);
            assert_eq!(filtered.len(), original.len());
            assert_ne!(&filtered[last..], &[0, 0]);
            assert_ne!(&filtered[last..], &original[last..]);
            assert!(power(&filtered) < previous);
            previous = power(&filtered);
        }
    }
}
