//! Brave Search, with a key.

use async_trait::async_trait;
use loki_core::slots::{Hit, SearchError, Searcher};
use reqwest::{Client, StatusCode, header::HeaderValue};
use serde::Deserialize;

use super::{
    hit,
    reach::{Trouble, accepted, client, read, secret_header, send},
};

const ADDRESS: &str = "https://api.search.brave.com/res/v1/web/search";
/// It refuses longer questions.
const MAX_CHARS: usize = 600;
const MAX_WORDS: usize = 75;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BraveConfig {
    /// The name of an environment variable, never the key itself.
    pub api_key_env: String,
}

pub struct Brave {
    client: Client,
    address: String,
    key: HeaderValue,
}

#[derive(Deserialize)]
struct Answer {
    /// Missing when nothing was found.
    #[serde(default)]
    web: Option<Web>,
}

#[derive(Deserialize)]
struct Web {
    #[serde(default)]
    results: Vec<Found>,
}

#[derive(Deserialize)]
struct Found {
    #[serde(default)]
    title: String,
    url: String,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    extra_snippets: Option<Vec<String>>,
    #[serde(default)]
    page_age: Option<String>,
}

impl Found {
    fn extract(&self) -> String {
        let more = self.extra_snippets.iter().flatten();
        let all: Vec<_> = self.description.iter().chain(more).cloned().collect();
        all.join(" … ")
    }
}

fn shortened(question: &str) -> String {
    let words: Vec<_> = question.split_whitespace().take(MAX_WORDS).collect();
    words.join(" ").chars().take(MAX_CHARS).collect()
}

/// It takes every question for an American one unless told otherwise.
pub(super) fn language(question: &str) -> &'static str {
    let has = |from: char, to: char| question.contains(|c| (from..=to).contains(&c));
    if has('\u{3041}', '\u{30FA}') {
        "ja"
    } else if has('\u{4E00}', '\u{9FFF}') {
        "zh-hant"
    } else {
        "en"
    }
}

impl Brave {
    pub fn new(key: String) -> Result<Self, String> {
        Self::at(ADDRESS, &key)
    }

    /// The address is no setting, or a key could be sent anywhere.
    pub(super) fn at(address: &str, key: &str) -> Result<Self, String> {
        Ok(Self {
            client: client(address)?,
            address: address.to_owned(),
            key: secret_header(key)?,
        })
    }

    async fn ask(&self, question: &str, limit: usize) -> Result<Vec<Hit>, Trouble> {
        let request = self
            .client
            .get(&self.address)
            .header("X-Subscription-Token", &self.key)
            .query(&[
                ("q", shortened(question).as_str()),
                ("count", &limit.to_string()),
                ("country", "ALL"),
                ("search_lang", language(question)),
                ("result_filter", "web"),
                ("text_decorations", "false"),
            ]);
        let (status, body) = send(request).await?;
        // A key it does not know gets the same status as a bad question.
        let is_about_key = matches!(
            status,
            StatusCode::NOT_FOUND | StatusCode::UNPROCESSABLE_ENTITY
        ) && String::from_utf8_lossy(&body).contains("SUBSCRIPTION_");
        if is_about_key {
            return Err(Trouble::KeyRefused);
        }
        accepted(status)?;
        let answer: Answer = read(&body)?;
        let hits = answer
            .web
            .iter()
            .flat_map(|web| &web.results)
            .filter_map(|found| {
                hit(
                    &found.title,
                    &found.url,
                    &found.extract(),
                    found.page_age.as_deref(),
                )
            });
        Ok(hits.take(limit).collect())
    }
}

#[async_trait]
impl Searcher for Brave {
    fn name(&self) -> &str {
        "Brave Search"
    }

    async fn search(&self, question: &str, limit: usize) -> Result<Vec<Hit>, SearchError> {
        Ok(self.ask(question, limit).await?)
    }
}
