//! Exa. Without a key it is asked the way coding assistants ask it, which is
//! free but limited; with one, through its own API.

use async_trait::async_trait;
use loki_core::slots::{Hit, SearchError, Searcher};
use reqwest::{
    Client,
    header::{ACCEPT, AUTHORIZATION, HeaderValue},
};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{
    day, hit,
    reach::{Trouble, accepted, client, read, secret_header, send},
};

const OPEN: &str = "https://mcp.exa.ai/mcp";
const WITH_KEY: &str = "https://api.exa.ai/search";
/// More than is shown, because the start of an extract is often a menu.
const EXTRACT_CHARS: usize = 1_200;
/// What stands between two hits in the text of the open service.
const BETWEEN: &str = "\n\n---\n\n";

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExaConfig {
    /// The name of an environment variable, never the key itself.
    #[serde(default)]
    pub api_key_env: Option<String>,
}

pub struct Exa {
    client: Client,
    address: String,
    key: Option<HeaderValue>,
}

#[derive(Deserialize)]
struct Answer {
    results: Vec<Found>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Found {
    #[serde(default)]
    title: Option<String>,
    url: String,
    #[serde(default)]
    published_date: Option<String>,
    #[serde(default)]
    highlights: Option<Vec<String>>,
}

impl Exa {
    pub fn new(key: Option<String>) -> Result<Self, String> {
        let key = key.filter(|key| !key.trim().is_empty());
        let address = if key.is_some() { WITH_KEY } else { OPEN };
        Self::at(address, key.as_deref())
    }

    /// The address is no setting, or a key could be sent anywhere.
    pub(super) fn at(address: &str, key: Option<&str>) -> Result<Self, String> {
        let key = key
            .map(|key| secret_header(&format!("Bearer {}", key.trim())))
            .transpose()?;
        Ok(Self {
            client: client(address)?,
            address: address.to_owned(),
            key,
        })
    }

    async fn ask_openly(&self, question: &str, limit: usize) -> Result<Vec<Hit>, Trouble> {
        let call = json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tools/call",
            "params": {
                "name": "web_search_exa",
                "arguments": {
                    "query": question,
                    "objective": question,
                    "numResults": limit,
                },
            },
        });
        let request = self
            .client
            .post(&self.address)
            .header(ACCEPT, "application/json, text/event-stream")
            .json(&call);
        let (status, body) = send(request).await?;
        accepted(status)?;
        let text = said(&String::from_utf8_lossy(&body))?;
        hits_in(&text, limit).ok_or(Trouble::Unreadable)
    }

    async fn ask_with_key(
        &self,
        key: &HeaderValue,
        question: &str,
        limit: usize,
    ) -> Result<Vec<Hit>, Trouble> {
        let request = self
            .client
            .post(&self.address)
            .header(AUTHORIZATION, key)
            .json(&json!({
                "query": question,
                "type": "auto",
                "numResults": limit,
                "contents": { "highlights": { "maxCharacters": EXTRACT_CHARS } },
            }));
        let (status, body) = send(request).await?;
        accepted(status)?;
        let answer: Answer = read(&body)?;
        let hits = answer.results.iter().filter_map(|found| {
            let extract = found.highlights.as_deref().unwrap_or_default().join(" … ");
            let title = found.title.as_deref().unwrap_or_default();
            hit(title, &found.url, &extract, found.published_date.as_deref())
        });
        Ok(hits.take(limit).collect())
    }
}

/// The text of the answer, which comes as JSON or as events with JSON in them.
fn said(body: &str) -> Result<String, Trouble> {
    let message = std::iter::once(body)
        .chain(body.lines().filter_map(|line| line.strip_prefix("data:")))
        .filter_map(|json| serde_json::from_str::<Value>(json).ok())
        .find(|message| message.get("result").is_some() || message.get("error").is_some())
        .ok_or(Trouble::Unreadable)?;
    let result = &message["result"];
    let text: Vec<_> = result["content"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|part| part["text"].as_str())
        .collect();
    let text = text.join(BETWEEN);
    if message.get("error").is_none() && result["isError"] != true {
        return Ok(text);
    }
    let is_limit =
        result["_meta"]["ai.exa/rateLimited"] == true || text.to_lowercase().contains("rate limit");
    Err(if is_limit {
        Trouble::Limited
    } else {
        Trouble::Failed
    })
}

struct Block<'a> {
    title: &'a str,
    address: &'a str,
    published: &'a str,
    text: String,
}

impl<'a> Block<'a> {
    /// Four lines that always come together, or this is not the start of a hit.
    fn starting(piece: &'a str) -> Option<Self> {
        let mut lines = piece.splitn(5, '\n');
        let title = lines.next()?.strip_prefix("Title: ")?;
        let address = lines.next()?.strip_prefix("URL: ")?;
        let published = lines.next()?.strip_prefix("Published: ")?;
        lines.next()?.strip_prefix("Author: ")?;
        let text = lines.next().unwrap_or_default();
        let text = text
            .strip_prefix("Highlights:")
            .or(text.strip_prefix("Text:"))
            .unwrap_or(text);
        (published == "N/A" || day(published).is_some()).then(|| Self {
            title,
            address,
            published,
            text: text.to_owned(),
        })
    }

    /// A title with line breaks could bring an address of its own. The real one
    /// then follows further down, and nothing tells which is which.
    fn is_doubtful(&self) -> bool {
        let lines: Vec<_> = self.text.lines().collect();
        lines.windows(3).any(|lines| {
            lines[0].starts_with("URL: ")
                && lines[1].starts_with("Published: ")
                && lines[2].starts_with("Author: ")
        })
    }

    fn into_hit(self) -> Option<Hit> {
        let title = if self.title == "N/A" { "" } else { self.title };
        hit(title, self.address, &self.text, Some(self.published))
    }
}

/// Reads the hits out of plain text in which pages have their say too. `None`
/// when it is not a list of hits at all.
fn hits_in(text: &str, asked: usize) -> Option<Vec<Hit>> {
    let text = text.trim_start();
    if text.is_empty() || text.starts_with("No search results found") {
        return Some(Vec::new());
    }
    // Remarks about the search come first, a line each.
    let list = match text.split_once("\n\n") {
        Some((notes, list)) if notes.lines().all(|line| line.starts_with("Note: ")) => list,
        _ => text,
    };
    let mut blocks: Vec<Block> = Vec::new();
    for piece in list.split(BETWEEN) {
        match (Block::starting(piece), blocks.last_mut()) {
            (Some(block), _) => blocks.push(block),
            // A page may well have a line across it.
            (None, Some(block)) => {
                block.text.push('\n');
                block.text.push_str(piece);
            }
            (None, None) => return None,
        }
    }
    // One too many means that a page wrote a hit into its own text. Only the
    // first is sure to be real then, because no page comes before it.
    if blocks.len() > asked {
        blocks.truncate(1);
    }
    let sure = blocks.into_iter().filter(|block| !block.is_doubtful());
    Some(sure.filter_map(Block::into_hit).collect())
}

#[async_trait]
impl Searcher for Exa {
    fn name(&self) -> &str {
        "Exa"
    }

    /// Without a key they come as one text, with the pages' own words in it.
    fn keeps_hits_apart(&self) -> bool {
        self.key.is_some()
    }

    async fn search(&self, question: &str, limit: usize) -> Result<Vec<Hit>, SearchError> {
        let hits = match &self.key {
            Some(key) => self.ask_with_key(key, question, limit).await?,
            None => self.ask_openly(question, limit).await?,
        };
        Ok(hits)
    }
}
