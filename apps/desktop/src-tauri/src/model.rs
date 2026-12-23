//! The model form, translated to and from the host's `[model]` table.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use toml::{Table, Value};

pub const KEY_NAME: &str = "LOKI_MODEL_API_KEY";
const SCRIPTED: &str = "scripted";
const OPENAI: &str = "openai_compatible";

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct ModelSettings {
    pub kind: String,
    pub base_url: String,
    pub model: String,
    pub has_key: bool,
}

#[derive(Debug, Deserialize)]
pub struct ModelChange {
    pub kind: String,
    pub base_url: String,
    pub model: String,
    /// `None` keeps the stored key, an empty string removes it.
    pub api_key: Option<String>,
}

fn text(table: &Table, name: &str) -> String {
    table
        .get(name)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned()
}

fn same_service(table: &Table, base_url: &str) -> bool {
    text(table, "kind") == OPENAI
        && text(table, "base_url").trim_end_matches('/') == base_url.trim_end_matches('/')
}

/// The key the current model uses, if it has one.
fn current_key(table: &Table, secrets: &HashMap<String, String>) -> Option<String> {
    let name = table.get("api_key_env")?.as_str()?;
    std::env::var(name)
        .ok()
        .or_else(|| secrets.get(name).cloned())
        .filter(|key| !key.is_empty())
}

/// The stored key, only for the address it was entered for.
pub fn key_for(table: &Table, secrets: &HashMap<String, String>, base_url: &str) -> Option<String> {
    same_service(table, base_url)
        .then(|| current_key(table, secrets))
        .flatten()
}

pub fn describe(table: &Table, secrets: &HashMap<String, String>) -> ModelSettings {
    ModelSettings {
        kind: text(table, "kind"),
        base_url: text(table, "base_url"),
        model: text(table, "model"),
        has_key: current_key(table, secrets).is_some(),
    }
}

/// Fine tuning written by hand survives a change of model on one service.
pub fn changed(table: &Table, change: &ModelChange) -> Table {
    if change.kind == SCRIPTED {
        return Table::from_iter([("kind".to_owned(), SCRIPTED.into())]);
    }
    let mut next = if same_service(table, &change.base_url) {
        table.clone()
    } else {
        Table::new()
    };
    next.insert("kind".into(), OPENAI.into());
    next.insert("base_url".into(), change.base_url.as_str().into());
    next.insert("model".into(), change.model.as_str().into());
    match change.api_key.as_deref() {
        Some("") => {
            next.remove("api_key_env");
        }
        Some(_) => {
            next.insert("api_key_env".into(), KEY_NAME.into());
        }
        None => {}
    }
    next
}

#[cfg(test)]
mod tests {
    use super::*;

    fn service() -> Table {
        toml::from_str(
            r#"
            kind = "openai_compatible"
            base_url = "https://one.example/v1"
            model = "a"
            temperature = 0.6
            api_key_env = "LOKI_TEST_KEY"
            "#,
        )
        .unwrap()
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
        let next = changed(&service(), &change("https://one.example/v1", None));
        assert_eq!(text(&next, "model"), "b");
        assert_eq!(text(&next, "api_key_env"), "LOKI_TEST_KEY");
        assert!(next.contains_key("temperature"));
    }

    #[test]
    fn a_stored_key_never_follows_to_another_address() {
        let secrets = HashMap::from([("LOKI_TEST_KEY".to_owned(), "secret".to_owned())]);
        let next = changed(&service(), &change("https://two.example/v1", None));
        assert!(!next.contains_key("api_key_env"));
        assert_eq!(
            key_for(&service(), &secrets, "https://one.example/v1/").as_deref(),
            Some("secret")
        );
        assert_eq!(
            key_for(&service(), &secrets, "https://two.example/v1"),
            None
        );
    }

    #[test]
    fn an_empty_key_removes_it() {
        let next = changed(&service(), &change("https://one.example/v1", Some("")));
        assert!(!next.contains_key("api_key_env"));
    }
}
