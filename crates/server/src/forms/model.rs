//! The model form, translated to and from the host's `[model]` table.

use std::collections::{BTreeMap, HashMap};

use loki_providers::{ANTHROPIC, OPENAI};
use serde::{Deserialize, Serialize};
use toml::{Table, Value};

pub const KEY_NAME: &str = "LOKI_MODEL_API_KEY";
const SCRIPTED: &str = "scripted";
pub const CODEX: &str = "codex";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TokenLimits {
    pub context_tokens: u32,
    pub max_output_tokens: u32,
}

impl TokenLimits {
    fn defaults(kind: &str) -> Option<Self> {
        let (context_tokens, max_output_tokens) = loki_providers::default_token_limits(kind)?;
        Some(Self {
            context_tokens,
            max_output_tokens,
        })
    }

    fn configured(kind: &str, table: &Table) -> Option<Self> {
        let defaults = Self::defaults(kind)?;
        let count = |name: &str| u32::try_from(table.get(name)?.as_integer()?).ok();
        Some(Self {
            context_tokens: count("context_tokens").unwrap_or(defaults.context_tokens),
            max_output_tokens: count("max_output_tokens").unwrap_or(defaults.max_output_tokens),
        })
    }
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct ModelSettings {
    pub kind: String,
    pub base_url: String,
    pub model: String,
    /// The only address the stored key is for.
    pub key_url: Option<String>,
    pub limits: Option<TokenLimits>,
    pub token_defaults: BTreeMap<&'static str, TokenLimits>,
}

#[derive(Debug, Deserialize)]
pub struct ModelChange {
    pub kind: String,
    pub base_url: String,
    pub model: String,
    /// `None` uses the stored key, if it was entered for this address.
    pub api_key: Option<String>,
    /// Absent in older clients and in the onboarding flow.
    pub limits: Option<TokenLimits>,
}

/// An API key and the one address it may be sent to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredKey {
    pub url: String,
    pub name: String,
    pub value: String,
}

impl StoredKey {
    pub fn is_for(&self, base_url: &str) -> bool {
        same_address(&self.url, base_url)
    }
}

fn same_address(one: &str, other: &str) -> bool {
    one.trim_end_matches('/') == other.trim_end_matches('/')
}

fn text(table: &Table, name: &str) -> String {
    table
        .get(name)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned()
}

/// The key the current model uses, or the one kept from an earlier service.
pub fn stored_key(
    table: &Table,
    secrets: &HashMap<String, String>,
    kept_for: Option<&str>,
) -> Option<StoredKey> {
    let (url, name) = match table.get("api_key_env").and_then(Value::as_str) {
        Some(name) => (text(table, "base_url"), name.to_owned()),
        None => (kept_for?.to_owned(), KEY_NAME.to_owned()),
    };
    let value = std::env::var(&name)
        .ok()
        .or_else(|| secrets.get(&name).cloned())
        .filter(|key| !key.is_empty())?;
    Some(StoredKey { url, name, value })
}

pub fn describe(table: &Table, key: Option<&StoredKey>) -> ModelSettings {
    let kind = text(table, "kind");
    ModelSettings {
        limits: TokenLimits::configured(&kind, table),
        token_defaults: [OPENAI, ANTHROPIC, CODEX]
            .into_iter()
            .filter_map(|k| Some((k, TokenLimits::defaults(k)?)))
            .collect(),
        kind,
        base_url: text(table, "base_url"),
        model: text(table, "model"),
        key_url: key.map(|key| key.url.clone()),
    }
}

/// Validate before writing a secret, changing the profile or restarting a host.
pub fn changed(
    table: &Table,
    change: &ModelChange,
    key: Option<&StoredKey>,
) -> Result<Table, String> {
    let mut next = model_fields(table, change, key);
    let Some(limits) = change.limits else {
        return Ok(next);
    };
    let defaults = TokenLimits::defaults(&change.kind).ok_or("此模型不支援自訂 token 額度")?;
    if limits.max_output_tokens == 0 || limits.max_output_tokens >= limits.context_tokens {
        return Err("輸出上限必須大於 0 且小於上下文長度".into());
    }
    if change.kind == CODEX && limits.max_output_tokens != defaults.max_output_tokens {
        return Err("ChatGPT 的輸出預留量固定，請調整上下文長度".into());
    }
    next.insert(
        "context_tokens".into(),
        i64::from(limits.context_tokens).into(),
    );
    if change.kind != CODEX {
        next.insert(
            "max_output_tokens".into(),
            i64::from(limits.max_output_tokens).into(),
        );
    }
    Ok(next)
}

/// Fine tuning written by hand survives a change of model on one service.
fn model_fields(table: &Table, change: &ModelChange, key: Option<&StoredKey>) -> Table {
    if change.kind == SCRIPTED {
        return Table::from_iter([("kind".to_owned(), SCRIPTED.into())]);
    }
    if change.kind == CODEX {
        let is_same = text(table, "kind") == CODEX;
        let mut next = if is_same { table.clone() } else { Table::new() };
        next.insert("kind".into(), CODEX.into());
        next.insert("model".into(), change.model.as_str().into());
        return next;
    }
    let kind = if change.kind == ANTHROPIC {
        ANTHROPIC
    } else {
        OPENAI
    };
    let is_same =
        text(table, "kind") == kind && same_address(&text(table, "base_url"), &change.base_url);
    let mut next = if is_same { table.clone() } else { Table::new() };
    next.insert("kind".into(), kind.into());
    next.insert("base_url".into(), change.base_url.as_str().into());
    next.insert("model".into(), change.model.as_str().into());
    if change.api_key.is_some() {
        next.insert("api_key_env".into(), KEY_NAME.into());
    } else if let Some(key) = key.filter(|key| key.is_for(&change.base_url)) {
        next.insert("api_key_env".into(), key.name.as_str().into());
    }
    next
}

#[cfg(test)]
mod tests {
    use super::*;

    const ONE: &str = "https://one.example/v1";
    const TWO: &str = "https://two.example/v1";

    fn service() -> Table {
        toml::from_str(&format!(
            "kind = \"openai_compatible\"\nbase_url = \"{ONE}\"\nmodel = \"a\"\n\
             temperature = 0.6\napi_key_env = \"LOKI_TEST_KEY\""
        ))
        .unwrap()
    }

    fn secrets() -> HashMap<String, String> {
        HashMap::from([("LOKI_TEST_KEY".to_owned(), "secret".to_owned())])
    }

    fn change(base_url: &str, api_key: Option<&str>) -> ModelChange {
        ModelChange {
            kind: OPENAI.into(),
            base_url: base_url.into(),
            model: "b".into(),
            api_key: api_key.map(str::to_owned),
            limits: None,
        }
    }

    #[test]
    fn limits_follow_the_service_and_legacy_edits_preserve_them() {
        let settings = describe(&service(), None);
        assert_eq!(settings.limits, Some(settings.token_defaults[OPENAI]));
        let limits = TokenLimits {
            context_tokens: 16384,
            max_output_tokens: 4096,
        };
        let mut edit = change(ONE, None);
        edit.limits = Some(limits);
        let saved = changed(&service(), &edit, None).unwrap();
        assert_eq!(saved["temperature"], service()["temperature"]);
        let legacy = changed(&saved, &change(ONE, None), None).unwrap();
        assert_eq!(describe(&legacy, None).limits, Some(limits));
        let other = changed(&saved, &change(TWO, None), None).unwrap();
        assert_eq!(describe(&other, None).limits, settings.limits);
        for output in [0, 16384, 16385] {
            edit.limits = Some(TokenLimits {
                max_output_tokens: output,
                ..limits
            });
            assert!(changed(&saved, &edit, None).is_err());
        }
    }

    #[test]
    fn codex_only_takes_a_context_window() {
        let mut edit = change("", None);
        edit.kind = CODEX.into();
        let mut budget = TokenLimits::defaults(CODEX).unwrap();
        budget.context_tokens = 32768;
        edit.limits = Some(budget);
        let saved = changed(&service(), &edit, None).unwrap();
        assert_eq!(saved["context_tokens"].as_integer(), Some(32768));
        assert!(!saved.contains_key("max_output_tokens"));
        assert_eq!(describe(&saved, None).limits, Some(budget));
        edit.limits.as_mut().unwrap().max_output_tokens = 1;
        assert!(changed(&saved, &edit, None).is_err());
    }

    #[test]
    fn the_same_service_keeps_its_tuning_and_key() {
        let key = stored_key(&service(), &secrets(), None);
        let next = changed(&service(), &change(ONE, None), key.as_ref()).unwrap();
        assert_eq!(text(&next, "model"), "b");
        assert_eq!(text(&next, "api_key_env"), "LOKI_TEST_KEY");
        assert!(next.contains_key("temperature"));
    }

    #[test]
    fn a_stored_key_never_follows_to_another_address() {
        let key = stored_key(&service(), &secrets(), None).unwrap();
        assert!(key.is_for("https://one.example/v1/"));
        assert!(!key.is_for(TWO));
        let next = changed(&service(), &change(TWO, None), Some(&key)).unwrap();
        assert!(!next.contains_key("api_key_env"));
    }

    #[test]
    fn another_dialect_keeps_the_key_of_its_address_but_no_tuning() {
        let key = stored_key(&service(), &secrets(), None);
        let change = ModelChange {
            kind: ANTHROPIC.into(),
            ..change(ONE, None)
        };
        let next = changed(&service(), &change, key.as_ref()).unwrap();
        assert_eq!(text(&next, "kind"), ANTHROPIC);
        assert_eq!(text(&next, "api_key_env"), "LOKI_TEST_KEY");
        assert!(!next.contains_key("temperature"));
    }

    #[test]
    fn codex_gets_no_address_and_no_key() {
        let key = stored_key(&service(), &secrets(), None);
        let change = ModelChange {
            kind: CODEX.into(),
            ..change(ONE, None)
        };
        let next = changed(&service(), &change, key.as_ref()).unwrap();
        assert_eq!(next.len(), 2);
        let tuned: Table =
            toml::from_str("kind = \"codex\"\nmodel = \"a\"\nreasoning_effort = \"high\"").unwrap();
        let next = changed(&tuned, &change, None).unwrap();
        assert_eq!(text(&next, "model"), "b");
        assert_eq!(text(&next, "reasoning_effort"), "high");
    }

    #[test]
    fn a_new_key_is_stored_under_the_apps_own_name() {
        let next = changed(&service(), &change(TWO, Some("new")), None).unwrap();
        assert_eq!(text(&next, "api_key_env"), KEY_NAME);
    }
}
