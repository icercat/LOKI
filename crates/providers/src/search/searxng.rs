//! SearXNG, which its owner runs, often on this computer or the local network.

use async_trait::async_trait;
use loki_core::slots::{Hit, SearchError, Searcher};
use reqwest::{Client, StatusCode};
use serde::Deserialize;

use super::{
    hit,
    reach::{Trouble, accepted, client, read, send},
};
use crate::openai::checked_base_url;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SearxNgConfig {
    /// For example `http://127.0.0.1:8888`.
    pub base_url: String,
}

pub struct SearxNg {
    client: Client,
    endpoint: String,
}

#[derive(Deserialize)]
struct Answer {
    results: Vec<Found>,
}

#[derive(Deserialize)]
struct Found {
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    url: Option<String>,
    #[serde(default)]
    content: Option<String>,
    #[serde(default, rename = "publishedDate")]
    published: Option<String>,
}

impl SearxNg {
    pub fn new(base_url: &str) -> Result<Self, String> {
        Ok(Self {
            client: client(base_url)?,
            endpoint: format!("{}/search", checked_base_url(base_url.trim())?),
        })
    }

    async fn ask(&self, question: &str, limit: usize) -> Result<Vec<Hit>, Trouble> {
        let request = self
            .client
            .get(&self.endpoint)
            .query(&[("q", question), ("format", "json")]);
        let (status, body) = send(request).await?;
        // This is how it says that its owner did not turn the format on.
        if status == StatusCode::FORBIDDEN {
            return Err(Trouble::NoJson);
        }
        accepted(status)?;
        let answer: Answer = read(&body)?;
        let hits = answer.results.iter().filter_map(|found| {
            hit(
                found.title.as_deref().unwrap_or_default(),
                found.url.as_deref()?,
                found.content.as_deref().unwrap_or_default(),
                found.published.as_deref(),
            )
        });
        Ok(hits.take(limit).collect())
    }
}

#[async_trait]
impl Searcher for SearxNg {
    fn name(&self) -> &str {
        "SearXNG"
    }

    async fn search(&self, question: &str, limit: usize) -> Result<Vec<Hit>, SearchError> {
        Ok(self.ask(question, limit).await?)
    }
}
