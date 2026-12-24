//! The search form, translated to and from the host's `[search]` table.

use std::{collections::HashMap, path::Path, sync::Arc};

use loki_core::slots::Searcher;
use loki_providers::{build_search, try_search};
use loki_server::{HostConfig, load_secrets, store_secret};
use serde::{Deserialize, Serialize};
use tokio::sync::Mutex;
use toml::{Table, Value};

use crate::shell::{Session, Shell};

/// What an empty table means.
const BUILT_IN: &str = "exa";
const SEARXNG: &str = "searxng";
const KEY: &str = "api_key_env";

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct SearchSettings {
    pub kind: String,
    pub base_url: String,
    /// Whether a key for this kind is stored.
    pub has_key: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SearchChange {
    pub kind: String,
    pub base_url: String,
    /// `None` uses the stored key, if there is one for this kind. An empty one
    /// goes on without.
    pub api_key: Option<String>,
}

/// Each kind has a name of its own, so no key ever goes to another service.
fn key_name(kind: &str) -> Option<&'static str> {
    match kind {
        BUILT_IN => Some("LOKI_EXA_API_KEY"),
        "brave" => Some("LOKI_BRAVE_API_KEY"),
        "tavily" => Some("LOKI_TAVILY_API_KEY"),
        _ => None,
    }
}

fn text<'a>(table: &'a Table, name: &str) -> &'a str {
    table.get(name).and_then(Value::as_str).unwrap_or_default()
}

fn kind_of(table: &Table) -> &str {
    match text(table, "kind") {
        "" => BUILT_IN,
        kind => kind,
    }
}

fn stored(secrets: &HashMap<String, String>, name: &str) -> Option<String> {
    std::env::var(name)
        .ok()
        .or_else(|| secrets.get(name).cloned())
        .filter(|key| !key.is_empty())
}

pub fn describe(table: &Table, secrets: &HashMap<String, String>) -> SearchSettings {
    SearchSettings {
        kind: kind_of(table).to_owned(),
        base_url: text(table, "base_url").to_owned(),
        has_key: stored(secrets, text(table, KEY)).is_some(),
    }
}

/// The key that was typed in, when this kind takes one.
fn new_key(change: &SearchChange) -> Option<(&'static str, &str)> {
    let key = change.api_key.as_deref()?.trim();
    key_name(&change.kind)
        .filter(|_| !key.is_empty())
        .map(|name| (name, key))
}

/// Details written by hand stay while the service does.
fn changed(table: &Table, change: &SearchChange, secrets: &HashMap<String, String>) -> Table {
    let is_same = kind_of(table) == change.kind;
    let mut next = if is_same { table.clone() } else { Table::new() };
    next.insert("kind".into(), change.kind.as_str().into());
    if change.kind == SEARXNG {
        next.insert("base_url".into(), change.base_url.trim().into());
    }
    let own_name = key_name(&change.kind);
    if let Some((name, _)) = new_key(change) {
        next.insert(KEY.into(), name.into());
    } else if change.api_key.is_some() {
        next.remove(KEY);
    } else if let Some(name) = own_name.filter(|name| stored(secrets, name).is_some())
        && !next.contains_key(KEY)
    {
        next.insert(KEY.into(), name.into());
    }
    next
}

/// A form that makes sense, before anything is written or stopped.
struct Plan {
    table: Table,
    key: Option<(&'static str, String)>,
    /// `None` when Loki should not search.
    searcher: Option<Arc<dyn Searcher>>,
}

impl Plan {
    fn new(data_dir: &Path, change: &SearchChange) -> Result<Self, String> {
        let config = HostConfig::load(data_dir).map_err(|error| error.to_string())?;
        let secrets = load_secrets(data_dir).map_err(|error| error.to_string())?;
        let table = changed(&config.search, change, &secrets);
        if change.kind == SEARXNG && change.base_url.trim().is_empty() {
            return Err("請填入 SearXNG 的網址".into());
        }
        let needs_key = key_name(&change.kind).is_some() && change.kind != BUILT_IN;
        if needs_key && !table.contains_key(KEY) {
            return Err("請填入 API 金鑰".into());
        }
        let key = new_key(change).map(|(name, key)| (name, key.to_owned()));
        let secret = |name: &str| match &key {
            Some((new, key)) if *new == name => Some(key.clone()),
            _ => stored(&secrets, name),
        };
        let searcher = build_search(&table, &secret)
            .map_err(|error| format!("設定不正確：{}", error.message))?;
        Ok(Self {
            table,
            key,
            searcher,
        })
    }

    fn save(&self, data_dir: &Path) -> Result<(), String> {
        let failed = |error| format!("無法儲存設定：{error}");
        if let Some((name, key)) = &self.key {
            store_secret(data_dir, name, Some(key)).map_err(failed)?;
        }
        HostConfig::replace_table(data_dir, "search", &self.table).map_err(failed)
    }
}

/// Searches once with the new settings, and keeps the old ones if that fails.
pub async fn apply(shell: &Mutex<Shell>, change: SearchChange) -> Result<Session, String> {
    let data_dir = shell.lock().await.data_dir.clone();
    let plan = Plan::new(&data_dir, &change)?;
    // This can take seconds, so nothing else waits for it.
    if let Some(searcher) = &plan.searcher {
        try_search(&**searcher).await?;
    }
    let mut shell = shell.lock().await;
    plan.save(&data_dir)?;
    shell.stop_host().await;
    Ok(shell.session().await)
}

#[cfg(test)]
mod tests {
    use wiremock::{Mock, MockServer, ResponseTemplate, matchers::path};

    use super::*;

    fn change(kind: &str, api_key: Option<&str>) -> SearchChange {
        SearchChange {
            kind: kind.into(),
            base_url: String::new(),
            api_key: api_key.map(str::to_owned),
        }
    }

    fn at(base_url: String) -> SearchChange {
        SearchChange {
            base_url,
            ..change(SEARXNG, None)
        }
    }

    fn now(folder: &Path) -> SearchSettings {
        let config = HostConfig::load(folder).unwrap();
        describe(&config.search, &load_secrets(folder).unwrap())
    }

    #[test]
    fn a_key_stays_with_its_service() {
        let folder = tempfile::tempdir().unwrap();
        let folder = folder.path();
        let apply = |change: SearchChange| {
            let plan = Plan::new(folder, &change)?;
            plan.save(folder)?;
            Ok::<_, String>(text(&plan.table, KEY).to_owned())
        };
        assert_eq!(
            (now(folder).kind.as_str(), now(folder).has_key),
            ("exa", false)
        );
        assert!(apply(change("brave", None)).unwrap_err().contains("金鑰"));
        assert!(apply(change("brave", Some(" "))).is_err());
        assert_eq!(now(folder).kind, "exa", "nothing was written");

        let brave = apply(change("brave", Some(" one "))).unwrap();
        assert!(now(folder).has_key);
        assert_eq!(load_secrets(folder).unwrap()[&brave], "one");
        assert!(
            apply(change("tavily", None)).is_err(),
            "the key is for another service"
        );
        assert_ne!(apply(change("tavily", Some("two"))).unwrap(), brave);
        assert_eq!(apply(change("exa", None)).unwrap(), "");
        assert!(!now(folder).has_key);

        assert_eq!(apply(change("brave", None)).unwrap(), brave, "it was kept");
        assert_eq!(load_secrets(folder).unwrap()[&brave], "one");
        assert!(apply(change("bing", None)).is_err());
    }

    #[test]
    fn details_written_by_hand_stay_with_their_service() {
        let table: Table = toml::from_str("kind = \"brave\"\napi_key_env = \"MINE\"").unwrap();
        let none = HashMap::new();
        assert_eq!(changed(&table, &change("brave", None), &none), table);
        assert!(!changed(&table, &change("tavily", None), &none).contains_key(KEY));
        assert_eq!(changed(&table, &change("off", None), &none).len(), 1);
        let own: Table = toml::from_str("kind = \"exa\"\napi_key_env = \"MINE\"").unwrap();
        assert!(!changed(&own, &change("exa", Some("")), &none).contains_key(KEY));
    }

    #[tokio::test]
    async fn only_a_service_that_answers_is_adopted() {
        let folder = tempfile::tempdir().unwrap();
        let shell = Mutex::new(Shell::new(folder.path().to_owned()));
        let server = MockServer::start().await;
        let found = r#"{"results": [{"title": "W", "url": "https://example.com/"}]}"#;
        Mock::given(path("/good/search"))
            .respond_with(ResponseTemplate::new(200).set_body_string(found))
            .mount(&server)
            .await;

        for (wrong, expected) in [
            (String::new(), "網址"),
            ("ftp://x".into(), "設定不正確"),
            (server.uri(), "HTTP 404"),
        ] {
            let problem = apply(&shell, at(wrong)).await.unwrap_err();
            assert!(problem.contains(expected), "{problem}");
        }
        assert_eq!(now(folder.path()).kind, "exa");

        let good = format!("{}/good", server.uri());
        apply(&shell, at(good.clone())).await.unwrap();
        let known = now(folder.path());
        assert_eq!((known.kind.as_str(), known.base_url), (SEARXNG, good));

        apply(&shell, change("off", None)).await.unwrap();
        assert_eq!(now(folder.path()).kind, "off");
        shell.lock().await.stop_host().await;
    }
}
