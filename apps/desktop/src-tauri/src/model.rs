//! The model form, translated to and from the host's `[model]` table.

use std::collections::HashMap;

use loki_providers::{ANTHROPIC, OPENAI};
use serde::{Deserialize, Serialize};
use toml::{Table, Value};

pub const KEY_NAME: &str = "LOKI_MODEL_API_KEY";
const SCRIPTED: &str = "scripted";
pub const CODEX: &str = "codex";

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct ModelSettings {
    pub kind: String,
    pub base_url: String,
    pub model: String,
    /// The only address the stored key is for.
    pub key_url: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct ModelChange {
    pub kind: String,
    pub base_url: String,
    pub model: String,
    /// `None` uses the stored key, if it was entered for this address.
    pub api_key: Option<String>,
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
    ModelSettings {
        kind: text(table, "kind"),
        base_url: text(table, "base_url"),
        model: text(table, "model"),
        key_url: key.map(|key| key.url.clone()),
    }
}

/// Fine tuning written by hand survives a change of model on one service.
pub fn changed(table: &Table, change: &ModelChange, key: Option<&StoredKey>) -> Table {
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
        }
    }

    #[test]
    fn the_same_service_keeps_its_tuning_and_key() {
        let key = stored_key(&service(), &secrets(), None);
        let next = changed(&service(), &change(ONE, None), key.as_ref());
        assert_eq!(text(&next, "model"), "b");
        assert_eq!(text(&next, "api_key_env"), "LOKI_TEST_KEY");
        assert!(next.contains_key("temperature"));
    }

    #[test]
    fn a_stored_key_never_follows_to_another_address() {
        let key = stored_key(&service(), &secrets(), None).unwrap();
        assert!(key.is_for("https://one.example/v1/"));
        assert!(!key.is_for(TWO));
        let next = changed(&service(), &change(TWO, None), Some(&key));
        assert!(!next.contains_key("api_key_env"));
    }

    #[test]
    fn another_dialect_keeps_the_key_of_its_address_but_no_tuning() {
        let key = stored_key(&service(), &secrets(), None);
        let change = ModelChange {
            kind: ANTHROPIC.into(),
            ..change(ONE, None)
        };
        let next = changed(&service(), &change, key.as_ref());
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
        let next = changed(&service(), &change, key.as_ref());
        assert_eq!(next.len(), 2);
        let tuned: Table =
            toml::from_str("kind = \"codex\"\nmodel = \"a\"\nreasoning_effort = \"high\"").unwrap();
        let next = changed(&tuned, &change, None);
        assert_eq!(text(&next, "model"), "b");
        assert_eq!(text(&next, "reasoning_effort"), "high");
    }

    #[test]
    fn a_new_key_is_stored_under_the_apps_own_name() {
        let next = changed(&service(), &change(TWO, Some("new")), None);
        assert_eq!(text(&next, "api_key_env"), KEY_NAME);
    }
}
