//! Searching the web, with a service that can be swapped.

mod brave;
mod exa;
mod reach;
mod searxng;
mod tavily;
#[cfg(test)]
mod tests;

use std::sync::Arc;

use loki_core::slots::{Hit, SearchError, Searcher};
use reqwest::Url;
use toml::Table;

use self::{
    brave::{Brave, BraveConfig},
    exa::{Exa, ExaConfig},
    reach::Trouble,
    searxng::{SearxNg, SearxNgConfig},
    tavily::{Tavily, TavilyConfig},
};
use crate::{
    SlotError,
    registry::{key_of, parse, split_kind},
    tools::web,
};

/// Longer ones are of no use in a list, and could fill it by themselves.
const MAX_ADDRESS_CHARS: usize = 500;
/// The day in a date such as `2026-12-24T08:00:00.000Z`.
const DAY_CHARS: usize = 10;

/// No table means the built-in one, which needs no key.
pub fn build_search(
    table: &Table,
    secret: &dyn Fn(&str) -> Option<String>,
) -> Result<Option<Arc<dyn Searcher>>, SlotError> {
    build(table, secret).map_err(|message| SlotError {
        slot: "search",
        message,
    })
}

fn build(
    table: &Table,
    secret: &dyn Fn(&str) -> Option<String>,
) -> Result<Option<Arc<dyn Searcher>>, String> {
    let (kind, rest) = if table.is_empty() {
        ("exa".to_owned(), Table::new())
    } else {
        split_kind(table)?
    };
    Ok(Some(match kind.as_str() {
        "exa" => {
            let config: ExaConfig = parse(rest)?;
            let key = key_of(config.api_key_env.as_deref(), secret)?;
            Arc::new(Exa::new(key)?)
        }
        "searxng" => {
            let config: SearxNgConfig = parse(rest)?;
            Arc::new(SearxNg::new(&config.base_url)?)
        }
        "brave" => {
            let config: BraveConfig = parse(rest)?;
            Arc::new(Brave::new(needed_key(&config.api_key_env, secret)?)?)
        }
        "tavily" => {
            let config: TavilyConfig = parse(rest)?;
            Arc::new(Tavily::new(needed_key(&config.api_key_env, secret)?)?)
        }
        "off" => {
            return match rest.keys().next() {
                Some(field) => Err(format!("{field}: unknown field")),
                None => Ok(None),
            };
        }
        other => {
            return Err(format!(
                "kind: unknown \"{other}\", expected exa, searxng, brave, tavily or off"
            ));
        }
    }))
}

fn needed_key(name: &str, secret: &dyn Fn(&str) -> Option<String>) -> Result<String, String> {
    key_of(Some(name), secret)?
        .filter(|key| !key.trim().is_empty())
        .ok_or_else(|| format!("api_key_env: {name} is empty"))
}

/// The day of a date, as far as it can be told.
fn day(date: &str) -> Option<String> {
    let date = date.trim();
    let start = date.get(..DAY_CHARS).unwrap_or_default();
    if chrono::NaiveDate::parse_from_str(start, "%Y-%m-%d").is_ok() {
        return Some(start.to_owned());
    }
    let written_out = chrono::DateTime::parse_from_rfc2822(date).ok()?;
    Some(written_out.format("%Y-%m-%d").to_string())
}

/// What a service found, unless its address is not one that Loki could read.
/// The address is written the way it will be compared later.
fn hit(title: &str, address: &str, text: &str, published: Option<&str>) -> Option<Hit> {
    let url = Url::parse(address.trim()).ok()?;
    web::check(&url).ok()?;
    if url.as_str().chars().count() > MAX_ADDRESS_CHARS {
        return None;
    }
    let title = match title.trim() {
        "" => url.host_str()?,
        title => title,
    };
    Some(Hit {
        title: title.to_owned(),
        text: text.trim().to_owned(),
        published: published.and_then(day),
        url: url.into(),
    })
}

/// Any working service finds something, and it says nothing about the user.
const HARMLESS: &str = "Wikipedia";

/// Asks one harmless question, for a screen that sets the service up. The
/// error is a sentence ready to show.
pub async fn try_search(searcher: &dyn Searcher) -> Result<usize, String> {
    match searcher.search(HARMLESS, 3).await {
        Ok(hits) if hits.is_empty() => Err("搜尋服務有回應，但沒有找到任何結果".into()),
        Ok(hits) => Ok(hits.len()),
        // It knows who asks and will answer again later.
        Err(error) if error == Trouble::Limited.into() => Ok(0),
        Err(error) => Err(for_people(&error)),
    }
}

/// The model reads these errors in English, like those of every other tool.
fn for_people(error: &SearchError) -> String {
    let known = [
        (Trouble::KeyRefused, "搜尋服務不接受這把金鑰"),
        (Trouble::Spent, "這把金鑰的搜尋額度已經用完"),
        (Trouble::TimedOut, "搜尋服務太久沒有回應"),
        (Trouble::Unreachable, "連不上搜尋服務，請檢查網路與網址"),
        (Trouble::Moved, "這個網址會轉到別處，請填入最後的網址"),
        (
            Trouble::NoJson,
            "SearXNG 沒有開放 JSON，請在它的 settings.yml 的 search.formats 加上 json",
        ),
        (Trouble::Unreadable, "這個服務的回應不是搜尋結果"),
    ];
    known
        .iter()
        .find(|(trouble, _)| trouble.to_string() == error.0)
        .map_or_else(
            || format!("搜尋沒有成功：{error}"),
            |(_, sentence)| (*sentence).to_owned(),
        )
}
