//! Tavily, with a key.

use async_trait::async_trait;
use loki_core::slots::{Hit, SearchError, Searcher};
use reqwest::{
    Client,
    header::{AUTHORIZATION, HeaderValue},
};
use serde::Deserialize;
use serde_json::json;

use super::{
    hit,
    reach::{Trouble, accepted, client, read, secret_header, send},
};

const ADDRESS: &str = "https://api.tavily.com/search";

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TavilyConfig {
    /// The name of an environment variable, never the key itself.
    pub api_key_env: String,
}

pub struct Tavily {
    client: Client,
    address: String,
    key: HeaderValue,
}

#[derive(Deserialize)]
struct Answer {
    results: Vec<Found>,
}

#[derive(Deserialize)]
struct Found {
    #[serde(default)]
    title: String,
    url: String,
    #[serde(default)]
    content: Option<String>,
    #[serde(default)]
    published_date: Option<String>,
}

impl Tavily {
    pub fn new(key: String) -> Result<Self, String> {
        Self::at(ADDRESS, &key)
    }

    /// The address is no setting, or a key could be sent anywhere.
    pub(super) fn at(address: &str, key: &str) -> Result<Self, String> {
        Ok(Self {
            client: client(address)?,
            address: address.to_owned(),
            key: secret_header(&format!("Bearer {}", key.trim()))?,
        })
    }

    async fn ask(&self, question: &str, limit: usize) -> Result<Vec<Hit>, Trouble> {
        let request = self
            .client
            .post(&self.address)
            .header(AUTHORIZATION, &self.key)
            .json(&json!({
                "query": question,
                "max_results": limit,
                "include_published_date": true,
            }));
        let (status, body) = send(request).await?;
        accepted(status)?;
        let answer: Answer = read(&body)?;
        let hits = answer.results.iter().filter_map(|found| {
            hit(
                &found.title,
                &found.url,
                found.content.as_deref().unwrap_or_default(),
                found.published_date.as_deref(),
            )
        });
        Ok(hits.take(limit).collect())
    }
}

#[async_trait]
impl Searcher for Tavily {
    fn name(&self) -> &str {
        "Tavily"
    }

    async fn search(&self, question: &str, limit: usize) -> Result<Vec<Hit>, SearchError> {
        Ok(self.ask(question, limit).await?)
    }
}
