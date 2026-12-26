//! The voice and hearing forms, translated to and from the host's `[voice]`
//! and `[hearing]` tables.

use loki_providers::VoiceDenoise;
use serde::{Deserialize, Serialize};
use toml::{Table, Value};

pub const OFF: &str = "off";
/// The helper that Loki fetches and runs itself.
pub const BUILT_IN: &str = "built_in";

/// The form offers one kind of service. Another one, set up in the config
/// file, is shown by its kind and stays as it is.
#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VoiceSettings {
    pub kind: String,
    pub base_url: String,
    /// Empty follows the character. Only VoxCPM and llama.cpp use a description.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub voice: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub denoise: Option<VoiceDenoise>,
}

pub fn describe(table: &Table) -> VoiceSettings {
    let text = |name: &str| {
        let value = table.get(name).and_then(Value::as_str);
        value.unwrap_or_default().to_owned()
    };
    let kind = text("kind");
    let voice = if matches!(kind.as_str(), BUILT_IN | "llama_cpp") {
        text("voice")
    } else {
        String::new()
    };
    let denoise = match (kind.as_str(), text("denoise").as_str()) {
        (BUILT_IN, "off") => Some(VoiceDenoise::Off),
        (BUILT_IN, "strong") => Some(VoiceDenoise::Strong),
        _ => None,
    };
    VoiceSettings {
        kind: if kind.is_empty() { OFF.into() } else { kind },
        base_url: text("base_url"),
        voice,
        denoise,
    }
}

/// Details written by hand stay while the service does.
pub fn changed(table: &Table, change: &VoiceSettings) -> Table {
    if change.kind == OFF {
        return Table::from_iter([("kind".to_owned(), OFF.into())]);
    }
    let previous = describe(table);
    let mut next = if previous.kind == change.kind && previous.base_url == change.base_url {
        table.clone()
    } else {
        Table::new()
    };
    next.insert("kind".into(), change.kind.as_str().into());
    // Codex and the helpers have no address to fill in.
    if !change.base_url.is_empty() {
        next.insert("base_url".into(), change.base_url.as_str().into());
    }
    if change.kind == BUILT_IN {
        match change.denoise.unwrap_or_default() {
            VoiceDenoise::Off => next.insert("denoise".into(), "off".into()),
            VoiceDenoise::Strong => next.insert("denoise".into(), "strong".into()),
            VoiceDenoise::Balanced => next.remove("denoise"),
        };
    }
    if matches!(change.kind.as_str(), BUILT_IN | "llama_cpp") {
        let words = change.voice.trim();
        if words.is_empty() {
            next.remove("voice");
        } else {
            next.insert("voice".into(), words.into());
        }
    }
    next
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn denoise_round_trips_and_default_preserves_existing_config() {
        let table: Table = toml::from_str("kind = 'built_in'\nvoice = 'calm'").unwrap();
        let mut change = describe(&table);
        for strength in [VoiceDenoise::Strong, VoiceDenoise::Off] {
            change.denoise = Some(strength);
            let updated = changed(&table, &change);
            assert_eq!(describe(&updated), change);
            assert_eq!(changed(&updated, &describe(&table)), table);
        }
    }

    #[test]
    fn changing_the_description_preserves_the_model_and_can_restore_the_theme() {
        let old: Table =
            toml::from_str("kind = 'llama_cpp'\nbase_url = 'http://localhost/v1'\nmodel = 'vox'")
                .unwrap();
        let mut change = describe(&old);
        change.voice = "  低沉平穩，台灣口音  ".into();
        let updated = changed(&old, &change);
        assert_eq!(describe(&updated).voice, "低沉平穩，台灣口音");
        change.voice.clear();
        assert_eq!(changed(&updated, &change), old);
    }

    #[test]
    fn details_stay_with_their_service() {
        let table: Table =
            toml::from_str("kind = \"llama_cpp\"\nbase_url = \"http://a/v1\"\nvoice = \"calm\"")
                .unwrap();
        let known = describe(&table);
        assert_eq!(changed(&table, &known), table);
        let other = VoiceSettings {
            base_url: "http://b/v1".into(),
            voice: String::new(),
            ..known
        };
        assert!(!changed(&table, &other).contains_key("voice"));
        assert_eq!(describe(&Table::new()).kind, OFF);
        let codex = VoiceSettings {
            kind: "codex".into(),
            base_url: String::new(),
            voice: String::new(),
            denoise: None,
        };
        assert_eq!(changed(&table, &codex).len(), 1);
    }
}
