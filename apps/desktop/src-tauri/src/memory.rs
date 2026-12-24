//! The memory form, translated to and from the host's `[memory]` table.

use std::{collections::HashMap, path::Path, sync::Arc, time::Duration};

use loki_core::slots::{Embedder, Purpose};
use loki_providers::build_slots;
use loki_server::{HostConfig, load_secrets, store_secret};
use serde::{Deserialize, Serialize};
use tokio::sync::Mutex;
use toml::{Table, Value};

use crate::{
    shell::{Session, Shell},
    voice::BUILT_IN,
};

const LEXICAL: &str = "lexical";
const SERVICE: &str = "openai_compatible";
const KEY: &str = "api_key_env";
const KEY_NAME: &str = "LOKI_MEMORY_API_KEY";
/// A local service may have to load the model first.
const ANSWER: Duration = Duration::from_secs(60);

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct MemorySettings {
    pub kind: String,
    pub base_url: String,
    pub model: String,
    /// Whether a key for this address is stored.
    pub has_key: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct MemoryChange {
    pub kind: String,
    pub base_url: String,
    pub model: String,
    /// `None` uses the stored key, if it was entered for this address. An empty
    /// one goes on without.
    pub api_key: Option<String>,
}

fn text<'a>(table: &'a Table, name: &str) -> &'a str {
    table.get(name).and_then(Value::as_str).unwrap_or_default()
}

fn kind_of(table: &Table) -> &str {
    match text(table, "kind") {
        "" => LEXICAL,
        kind => kind,
    }
}

fn stored(secrets: &HashMap<String, String>, name: &str) -> Option<String> {
    std::env::var(name)
        .ok()
        .or_else(|| secrets.get(name).cloned())
        .filter(|key| !key.is_empty())
}

pub fn describe(table: &Table, secrets: &HashMap<String, String>) -> MemorySettings {
    MemorySettings {
        kind: kind_of(table).to_owned(),
        base_url: text(table, "base_url").to_owned(),
        model: text(table, "model").to_owned(),
        has_key: stored(secrets, text(table, KEY)).is_some(),
    }
}

/// Another way to find memories, bringing the same number of them.
fn anew(table: &Table, kind: &str) -> Table {
    let recall = table.get("recall").cloned();
    let recall = recall.map(|recall| ("recall".to_owned(), recall));
    std::iter::once(("kind".to_owned(), kind.into()))
        .chain(recall)
        .collect()
}

/// `None` when the helper is not what finds memories.
pub fn without_helper(table: &Table) -> Option<Table> {
    (kind_of(table) == BUILT_IN).then(|| anew(table, LEXICAL))
}

/// Fine tuning written by hand survives as long as the service and model do,
/// and a key as long as the address.
fn changed(table: &Table, change: &MemoryChange) -> Table {
    if change.kind != SERVICE {
        let is_same = kind_of(table) == change.kind;
        return if is_same && table.contains_key("kind") {
            table.clone()
        } else {
            anew(table, &change.kind)
        };
    }
    let (base_url, model) = (change.base_url.trim(), change.model.trim());
    let is_same_service = kind_of(table) == SERVICE && text(table, "base_url") == base_url;
    let mut next = if is_same_service && text(table, "model") == model {
        table.clone()
    } else {
        anew(table, SERVICE)
    };
    next.insert("base_url".into(), base_url.into());
    next.insert("model".into(), model.into());
    let key = match change.api_key.as_deref().map(str::trim) {
        Some("") => None,
        Some(_) => Some(Value::from(KEY_NAME)),
        None => table.get(KEY).filter(|_| is_same_service).cloned(),
    };
    next.remove(KEY);
    next.extend(key.map(|name| (KEY.to_owned(), name)));
    next
}

/// A form that makes sense, before anything is written or stopped.
struct Plan {
    table: Table,
    key: Option<String>,
    /// Only a service that somebody else runs has to be tried.
    service: Option<Arc<dyn Embedder>>,
}

impl Plan {
    fn new(data_dir: &Path, change: &MemoryChange) -> Result<Self, String> {
        let config = HostConfig::load(data_dir).map_err(|error| error.to_string())?;
        let secrets = load_secrets(data_dir).map_err(|error| error.to_string())?;
        let table = changed(&config.memory, change);
        let key = change.api_key.as_deref().map(str::trim);
        let key = key
            .filter(|key| change.kind == SERVICE && !key.is_empty())
            .map(str::to_owned);
        let secret = |name: &str| match &key {
            Some(key) if name == KEY_NAME => Some(key.clone()),
            _ => stored(&secrets, name),
        };
        let slots = build_slots(&config.model, &config.context, &table, &secret)
            .map_err(|error| format!("設定不正確：{}", error.message))?;
        Ok(Self {
            table,
            key,
            service: slots
                .memory
                .filter(|_| change.kind == SERVICE)
                .map(|memory| memory.embedder),
        })
    }

    fn save(&self, data_dir: &Path) -> Result<(), String> {
        let failed = |error| format!("無法儲存設定：{error}");
        if let Some(key) = &self.key {
            store_secret(data_dir, KEY_NAME, Some(key)).map_err(failed)?;
        }
        HostConfig::replace_table(data_dir, "memory", &self.table).map_err(failed)
    }
}

async fn try_out(embedder: &dyn Embedder) -> Result<(), String> {
    let texts = ["你好".to_owned()];
    match tokio::time::timeout(ANSWER, embedder.embed(&texts, Purpose::Query)).await {
        Ok(Ok(_)) => Ok(()),
        Ok(Err(error)) => Err(format!("這個模型無法用來找回記憶：{error}")),
        Err(_) => Err("服務太久沒有回應".into()),
    }
}

/// Asks the service once, and keeps the old settings if that fails.
pub async fn apply(shell: &Mutex<Shell>, change: MemoryChange) -> Result<Session, String> {
    let data_dir = shell.lock().await.data_dir.clone();
    let plan = Plan::new(&data_dir, &change)?;
    // This can take a while, so nothing else waits for it.
    if let Some(service) = &plan.service {
        try_out(&**service).await?;
    }
    let mut shell = shell.lock().await;
    plan.save(&data_dir)?;
    shell.stop_host().await;
    Ok(shell.session().await)
}

#[cfg(test)]
mod tests {
    use wiremock::{
        Mock, MockServer, ResponseTemplate,
        matchers::{header, path},
    };

    use super::*;

    fn service(base_url: &str, model: &str, api_key: Option<&str>) -> MemoryChange {
        MemoryChange {
            kind: SERVICE.into(),
            base_url: base_url.into(),
            model: model.into(),
            api_key: api_key.map(str::to_owned),
        }
    }

    fn kind(kind: &str) -> MemoryChange {
        MemoryChange {
            kind: kind.into(),
            ..service("", "", None)
        }
    }

    #[test]
    fn tuning_stays_with_its_model_and_the_amount_always_stays() {
        let table: Table = toml::from_str(
            "kind = \"openai_compatible\"\nbase_url = \"http://x/v1\"\nmodel = \"a\"\n\
             min_score = 0.4\nrecall = 3\napi_key_env = \"MINE\"",
        )
        .unwrap();
        assert_eq!(changed(&table, &service("http://x/v1", "a", None)), table);

        let other = changed(&table, &service("http://x/v1", "b", None));
        assert!(!other.contains_key("min_score") && other.contains_key("recall"));
        assert_eq!(text(&other, KEY), "MINE");
        let elsewhere = changed(&table, &service("http://y/v1", "a", None));
        assert!(!elsewhere.contains_key(KEY), "the key is for another place");
        assert!(!changed(&table, &service("http://x/v1", "a", Some(""))).contains_key(KEY));

        let built_in = changed(&table, &kind(BUILT_IN));
        assert_eq!(built_in.len(), 2);
        assert_eq!(kind_of(&without_helper(&built_in).unwrap()), LEXICAL);
        assert_eq!(without_helper(&table), None);
        assert_eq!(kind_of(&Table::new()), LEXICAL);
    }

    #[tokio::test]
    async fn only_a_service_that_answers_is_adopted() {
        let folder = tempfile::tempdir().unwrap();
        let shell = Mutex::new(Shell::new(folder.path().to_owned()));
        let server = MockServer::start().await;
        let vectors = r#"{"data": [{"index": 0, "embedding": [0.1, 0.2]}]}"#;
        Mock::given(path("/v1/embeddings"))
            .and(header("authorization", "Bearer one"))
            .respond_with(ResponseTemplate::new(200).set_body_string(vectors))
            .mount(&server)
            .await;
        let url = format!("{}/v1", server.uri());
        let now = || {
            let config = HostConfig::load(folder.path()).unwrap();
            describe(&config.memory, &load_secrets(folder.path()).unwrap())
        };

        let problem = apply(&shell, service(&url, "m", None)).await.unwrap_err();
        assert!(problem.contains("無法用來找回記憶"), "{problem}");
        assert_eq!(now().kind, LEXICAL);

        apply(&shell, service(&url, "m", Some(" one ")))
            .await
            .unwrap();
        assert!(now().has_key);
        apply(&shell, service(&url, "other", None)).await.unwrap();
        assert_eq!((now().model.as_str(), now().has_key), ("other", true));
        apply(&shell, kind("off")).await.unwrap();
        assert_eq!((now().kind.as_str(), now().has_key), ("off", false));
        shell.lock().await.stop_host().await;
    }
}
