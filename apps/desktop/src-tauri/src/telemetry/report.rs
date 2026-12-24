//! Everything a report can hold. There is no text of the user's anywhere in
//! here, and no field that could take one: only numbers, closed lists, the
//! app's version and what the graphics card calls itself.

use std::{collections::BTreeMap, path::Path};

use loki_helpers::{HelperError, vram};
use loki_server::HostConfig;
use serde::{Deserialize, Serialize};
use toml::{Table, Value};
use uuid::Uuid;

use crate::prefs::{Mode, Prefs};

/// Goes up when the receiver has to read reports differently.
const FORMAT: u32 = 1;
/// The receiver takes no larger counts.
const MOST: u32 = 100_000;
const LONGEST_CARD_NAME: usize = 64;
const LAST_STEP: u8 = 9;
/// Where Ollama listens unless told otherwise.
const OLLAMA_PORT: &str = ":11434";

/// How long something took, coarse enough to say nothing about its content.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Took {
    #[serde(rename = "under_500ms")]
    HalfSecond,
    #[serde(rename = "under_1s")]
    Second,
    #[serde(rename = "under_2s")]
    TwoSeconds,
    #[serde(rename = "under_5s")]
    FiveSeconds,
    #[serde(rename = "under_15s")]
    FifteenSeconds,
    #[serde(rename = "under_60s")]
    Minute,
    #[serde(rename = "over_60s")]
    Longer,
}

impl From<u32> for Took {
    fn from(ms: u32) -> Self {
        match ms {
            0..500 => Self::HalfSecond,
            500..1_000 => Self::Second,
            1_000..2_000 => Self::TwoSeconds,
            2_000..5_000 => Self::FiveSeconds,
            5_000..15_000 => Self::FifteenSeconds,
            15_000..60_000 => Self::Minute,
            _ => Self::Longer,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Ok,
    Network,
    Damaged,
    DiskFull,
    Other,
}

impl From<&HelperError> for Outcome {
    fn from(error: &HelperError) -> Self {
        match error {
            HelperError::Network(_) => Self::Network,
            HelperError::Damaged(_) => Self::Damaged,
            HelperError::DiskFull => Self::DiskFull,
            _ => Self::Other,
        }
    }
}

/// Why a reply, a voice or a recording failed, never with its details.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Code {
    Unreachable,
    Unauthorized,
    RateLimited,
    TimedOut,
    Unpaid,
    Rejected,
    ToolsUnsupported,
    InvalidResponse,
    Interrupted,
    MessageTooLong,
    ContextFailed,
    HostStopped,
    HostFailed,
    SpeechFailed,
    HearingFailed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Feature {
    Chat,
    Voice,
    Hearing,
    QuickWindow,
    Tools,
    Watch,
    Dream,
    Themes,
    PetDrawing,
}

/// How far the first start got.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "u8")]
pub struct Step(u8);

impl TryFrom<u8> for Step {
    type Error = &'static str;

    fn try_from(step: u8) -> Result<Self, Self::Error> {
        if step > LAST_STEP {
            return Err("there is no such step");
        }
        Ok(Self(step))
    }
}

/// What can be noted. A page of the app can send these and nothing else.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Event {
    FirstToken { ms: u32 },
    Reply { ms: u32 },
    Speech { ms: u32 },
    Install { outcome: Outcome },
    Error { code: Code },
    Used { feature: Feature },
    Onboarding { step: Step },
}

type Tally<K> = BTreeMap<K, u32>;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Counts {
    features: Tally<Feature>,
    first_token: Tally<Took>,
    reply: Tally<Took>,
    speech: Tally<Took>,
    installs: Tally<Outcome>,
    errors: Tally<Code>,
    /// The last step of the onboarding that was reached on this day.
    onboarding: Option<Step>,
}

fn count<K: Ord>(tally: &mut Tally<K>, key: K) {
    let known = tally.entry(key).or_default();
    *known = known.saturating_add(1).min(MOST);
}

impl Counts {
    pub fn add(&mut self, event: Event) {
        match event {
            Event::FirstToken { ms } => count(&mut self.first_token, ms.into()),
            Event::Reply { ms } => count(&mut self.reply, ms.into()),
            Event::Speech { ms } => count(&mut self.speech, ms.into()),
            Event::Install { outcome } => count(&mut self.installs, outcome),
            Event::Error { code } => count(&mut self.errors, code),
            Event::Used { feature } => count(&mut self.features, feature),
            Event::Onboarding { step } => self.onboarding = self.onboarding.max(Some(step)),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModelKind {
    Scripted,
    Codex,
    Ollama,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SoundKind {
    Off,
    BuiltIn,
    Codex,
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Card {
    pub name: String,
    pub memory_gb: u32,
}

/// The computer and how Loki is set up on it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct About {
    pub version: String,
    pub os: String,
    pub arch: String,
    pub graphics: Option<Card>,
    pub model: ModelKind,
    pub voice: SoundKind,
    pub hearing: SoundKind,
}

fn text<'a>(table: &'a Table, name: &str) -> &'a str {
    table.get(name).and_then(Value::as_str).unwrap_or_default()
}

/// Only the kind leaves this function, neither the address nor the model.
fn model_kind(table: &Table) -> ModelKind {
    match text(table, "kind") {
        "scripted" => ModelKind::Scripted,
        "codex" => ModelKind::Codex,
        _ if text(table, "base_url").contains(OLLAMA_PORT) => ModelKind::Ollama,
        _ => ModelKind::Other,
    }
}

fn sound_kind(table: &Table) -> SoundKind {
    match text(table, "kind") {
        "" | "off" => SoundKind::Off,
        "built_in" => SoundKind::BuiltIn,
        "codex" => SoundKind::Codex,
        _ => SoundKind::Other,
    }
}

/// The driver's name for the card, held to plain characters.
fn card() -> Option<Card> {
    let card = vram()?;
    let plain = |letter: &char| letter.is_ascii_alphanumeric() || " -_.()/".contains(*letter);
    Some(Card {
        name: card
            .card
            .chars()
            .filter(plain)
            .take(LONGEST_CARD_NAME)
            .collect(),
        memory_gb: (card.total_mb + 512) / 1024,
    })
}

impl About {
    pub fn here(data_dir: &Path) -> Self {
        let own = Prefs::load(data_dir).mode == Mode::Embedded;
        // A host elsewhere is somebody else's to describe.
        let config = own.then(|| HostConfig::load(data_dir).ok()).flatten();
        let sound = |table: Option<&Table>| table.map_or(SoundKind::Other, sound_kind);
        Self {
            version: env!("CARGO_PKG_VERSION").into(),
            os: std::env::consts::OS.into(),
            arch: std::env::consts::ARCH.into(),
            graphics: card(),
            model: config
                .as_ref()
                .map_or(ModelKind::Other, |config| model_kind(&config.model)),
            voice: sound(config.as_ref().map(|config| &config.voice)),
            hearing: sound(config.as_ref().map(|config| &config.hearing)),
        }
    }
}

/// One day of one installation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Report {
    pub format: u32,
    /// Random, and made anew each time somebody agrees.
    pub id: Uuid,
    /// In UTC, as `2026-12-24`.
    pub day: String,
    pub about: About,
    pub counts: Counts,
}

impl Report {
    pub fn new(id: Uuid, day: &str, about: About) -> Self {
        Self {
            format: FORMAT,
            id,
            day: day.into(),
            about,
            counts: Counts::default(),
        }
    }

    /// The one text that is both shown and sent.
    pub fn text(&self) -> serde_json::Result<String> {
        serde_json::to_string_pretty(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(text: &str) -> serde_json::Result<Event> {
        serde_json::from_str(text)
    }

    #[test]
    fn a_page_can_only_send_what_is_on_the_list() {
        assert!(event(r#"{"kind":"used","feature":"chat"}"#).is_ok());
        assert!(event(r#"{"kind":"onboarding","step":3}"#).is_ok());
        for refused in [
            r#"{"kind":"said","text":"hello"}"#,
            r#"{"kind":"used","feature":"hello"}"#,
            r#"{"kind":"used","feature":"chat","text":"hello"}"#,
            r#"{"kind":"error","code":"C:\\Users"}"#,
            r#"{"kind":"reply","ms":"hello"}"#,
            r#"{"kind":"onboarding","step":10}"#,
        ] {
            assert!(event(refused).is_err(), "{refused}");
        }
    }

    #[test]
    fn a_service_is_named_by_its_kind_alone() {
        let kind = |text: &str| model_kind(&text.parse().unwrap());
        assert_eq!(kind("kind = 'codex'"), ModelKind::Codex);
        let ollama = "kind = 'openai_compatible'\nbase_url = 'http://127.0.0.1:11434/v1'";
        assert_eq!(kind(ollama), ModelKind::Ollama);
        let other = "kind = 'openai_compatible'\nbase_url = 'https://secret.example/v1'";
        assert_eq!(kind(other), ModelKind::Other);
    }

    /// The receiver's tests read the same file, so both agree on the format.
    #[test]
    fn the_receiver_knows_a_full_report() {
        let about = About {
            version: "0.3.0".into(),
            os: "windows".into(),
            arch: "x86_64".into(),
            graphics: Some(Card {
                name: "NVIDIA GeForce RTX 5090".into(),
                memory_gb: 32,
            }),
            model: ModelKind::Ollama,
            voice: SoundKind::BuiltIn,
            hearing: SoundKind::Off,
        };
        let mut report = Report::new(Uuid::nil(), "2026-12-24", about);
        for ms in [100, 700, 1_500, 4_000, 9_000, 30_000, 90_000] {
            report.counts.add(Event::FirstToken { ms });
            report.counts.add(Event::Reply { ms });
            report.counts.add(Event::Speech { ms });
        }
        let all = |names: &str| -> Vec<Event> {
            serde_json::from_str(names).expect("events that are on the list")
        };
        for event in all(include_str!(
            "../../../../../services/telemetry/test/events.json"
        )) {
            report.counts.add(event);
        }
        let known = include_str!("../../../../../services/telemetry/test/report.json");
        assert_eq!(report.text().unwrap(), known.trim_end());
        assert!(known.len() < 4096);
    }
}
