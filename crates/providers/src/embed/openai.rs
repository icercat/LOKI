//! Any service with the OpenAI embeddings API, Ollama included.

use std::time::Duration;

use async_trait::async_trait;
use loki_core::slots::{EmbedError, Embedder, ModelError, Purpose};
use reqwest::Client;
use serde::Deserialize;
use serde_json::json;

use crate::openai::{authorized, checked, checked_base_url, client, describe, sending_failed};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

/// What a known model expects before each text, and where unrelated texts end.
struct Habits {
    query: &'static str,
    document: &'static str,
    min_score: f32,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OpenAiEmbedderConfig {
    /// Up to and including the version, for example `http://127.0.0.1:11434/v1`.
    pub base_url: String,
    pub model: String,
    /// The name of an environment variable, never the key itself.
    #[serde(default)]
    pub api_key_env: Option<String>,
    /// Put before a question. Known models have their own default.
    #[serde(default)]
    pub query_prefix: Option<String>,
    /// Put before what is remembered.
    #[serde(default)]
    pub document_prefix: Option<String>,
    /// From 0 to 1; memories less similar than this are left out.
    #[serde(default)]
    pub min_score: Option<f32>,
}

pub struct OpenAiEmbedder {
    client: Client,
    endpoint: String,
    api_key: Option<String>,
    config: OpenAiEmbedderConfig,
    habits: Habits,
}

#[derive(Deserialize)]
struct Answer {
    data: Vec<Item>,
}

#[derive(Deserialize)]
struct Item {
    #[serde(default)]
    index: usize,
    embedding: Vec<f32>,
}

fn habits(model: &str) -> Habits {
    let name = model.to_lowercase();
    if name.contains("arctic-embed") {
        Habits {
            query: "query: ",
            document: "",
            min_score: 0.3,
        }
    } else if name.contains("nomic-embed-text") {
        Habits {
            query: "search_query: ",
            document: "search_document: ",
            min_score: 0.6,
        }
    } else {
        Habits {
            query: "",
            document: "",
            min_score: 0.35,
        }
    }
}

fn failed(error: ModelError) -> EmbedError {
    EmbedError(error.to_string())
}

impl OpenAiEmbedder {
    pub fn new(config: OpenAiEmbedderConfig, api_key: Option<String>) -> Result<Self, String> {
        if config.model.trim().is_empty() {
            return Err("model: must not be empty".into());
        }
        if config
            .min_score
            .is_some_and(|score| !(0.0..=1.0).contains(&score))
        {
            return Err("min_score: must be between 0 and 1".into());
        }
        Ok(Self {
            client: client(&config.base_url, CONNECT_TIMEOUT)?,
            endpoint: format!("{}/embeddings", checked_base_url(&config.base_url)?),
            api_key: api_key.filter(|key| !key.is_empty()),
            habits: habits(&config.model),
            config,
        })
    }

    fn prefix(&self, purpose: Purpose) -> &str {
        let (custom, usual) = match purpose {
            Purpose::Query => (&self.config.query_prefix, self.habits.query),
            Purpose::Document => (&self.config.document_prefix, self.habits.document),
        };
        custom.as_deref().unwrap_or(usual)
    }
}

#[async_trait]
impl Embedder for OpenAiEmbedder {
    fn id(&self) -> String {
        match &self.config.document_prefix {
            Some(prefix) => format!("{} ({})", self.config.model, prefix.trim()),
            None => self.config.model.clone(),
        }
    }

    fn min_score(&self) -> f32 {
        self.config.min_score.unwrap_or(self.habits.min_score)
    }

    async fn embed(&self, texts: &[String], purpose: Purpose) -> Result<Vec<Vec<f32>>, EmbedError> {
        let prefix = self.prefix(purpose);
        let input: Vec<_> = texts.iter().map(|text| format!("{prefix}{text}")).collect();
        let request = self
            .client
            .post(&self.endpoint)
            .json(&json!({ "model": self.config.model, "input": input }));
        let response = authorized(request, self.api_key.as_deref())
            .send()
            .await
            .map_err(|error| failed(sending_failed(&error)))?;
        let mut answer: Answer = checked(response)
            .await
            .map_err(failed)?
            .json()
            .await
            .map_err(|error| EmbedError(describe(&error)))?;
        answer.data.sort_by_key(|item| item.index);
        let vectors: Vec<_> = answer.data.into_iter().map(|item| item.embedding).collect();
        let length = vectors.first().map_or(0, Vec::len);
        if vectors.len() != texts.len()
            || length == 0
            || vectors.iter().any(|vector| vector.len() != length)
        {
            return Err(EmbedError(
                "the service did not return one vector per text".into(),
            ));
        }
        Ok(vectors)
    }
}
