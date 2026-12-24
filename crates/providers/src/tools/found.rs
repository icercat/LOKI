//! Remembers the pages that searches found. Reading one of them needs no yes.

use std::{
    collections::VecDeque,
    sync::{Mutex, PoisonError},
};

use loki_core::slots::Hit;
use reqwest::Url;

/// How many addresses are remembered, the latest ones.
const KEPT: usize = 200;
/// A piece of an address that is this long is in a question by no accident.
const ECHO_CHARS: usize = 12;

/// Only ever in memory.
#[derive(Default)]
pub(super) struct Found(Mutex<VecDeque<Url>>);

impl Found {
    /// Only this very address counts. With a longer one, or one that merely
    /// looks alike, a page could have the model carry something out to it.
    pub fn has(&self, address: &Url) -> bool {
        let known = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        known.contains(address)
    }

    /// Where the service does not keep hits `apart`, a page may have written
    /// some of them. Then a site has one address at a time, or it could tell
    /// from the ones that are read what the model wants it to know.
    pub fn remember(&self, question: &str, hits: &[Hit], apart: bool) {
        let question = plain(question);
        let new = hits
            .iter()
            .filter_map(|hit| Url::parse(&hit.url).ok())
            .filter(|address| !is_from(&question, address));
        let mut known = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let earlier = known.len();
        for address in new {
            if apart {
                known.retain(|other| *other != address);
                known.push_back(address);
                continue;
            }
            let site = site_of(&address);
            // The first of a list is the best and the least likely to be forged.
            let is_second = known
                .iter()
                .skip(earlier)
                .any(|other| site_of(other) == site);
            if !is_second {
                known.push_back(address);
            }
        }
        if !apart {
            let new: Vec<_> = known.drain(earlier..).collect();
            known.retain(|old| new.iter().all(|address| site_of(address) != site_of(old)));
            known.extend(new);
        }
        let surplus = known.len().saturating_sub(KEPT);
        known.drain(..surplus);
    }
}

/// The last two names of a host. With `github.io` and the like that is more
/// than one owner, which only means asking once more than needed.
fn site_of(address: &Url) -> String {
    let host = address.host_str().unwrap_or_default().trim_end_matches('.');
    let mut names = host.rsplitn(3, '.');
    match (names.next(), names.next()) {
        (Some(last), Some(first)) if address.domain().is_some() => format!("{first}.{last}"),
        _ => host.to_owned(),
    }
}

/// A service may hand an address in the question straight back, and then it was
/// the model that came up with it.
fn is_from(question: &str, address: &Url) -> bool {
    let site = site_of(address);
    let is_echo = || {
        plain(&address.as_str()[address.origin().ascii_serialization().len()..])
            .split(['/', '?', '&', '=', '#'])
            .any(|piece| piece.chars().count() >= ECHO_CHARS && question.contains(piece))
    };
    // Those that are not plain letters are written another way in a question.
    site.is_empty() || address.as_str().contains("xn--") || question.contains(&site) || is_echo()
}

/// Small letters, with the other ways to write a character in an address undone.
fn plain(text: &str) -> String {
    let narrow: String = text
        .chars()
        .map(|c| match c {
            '。' | '｡' => '.',
            '\u{ff01}'..='\u{ff5e}' => char::from_u32(u32::from(c) - 0xfee0).unwrap_or(c),
            _ => c,
        })
        .filter(|c| {
            !matches!(
                c,
                '\u{ad}' | '\u{200b}'..='\u{200f}' | '\u{2060}' | '\u{feff}'
            )
        })
        .collect();
    unescaped(&narrow).to_lowercase()
}

fn unescaped(text: &str) -> String {
    let mut bytes = Vec::with_capacity(text.len());
    let mut rest = text.as_bytes();
    while let Some((&first, after)) = rest.split_first() {
        let code = (first == b'%')
            .then(|| after.get(..2))
            .flatten()
            .filter(|digits| digits.iter().all(u8::is_ascii_hexdigit))
            .and_then(|digits| std::str::from_utf8(digits).ok())
            .and_then(|digits| u8::from_str_radix(digits, 16).ok());
        bytes.push(code.unwrap_or(first));
        rest = if code.is_some() { &after[2..] } else { after };
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hit(url: &str) -> Hit {
        Hit {
            title: "標題".into(),
            url: url.into(),
            text: String::new(),
            published: None,
        }
    }

    fn at(address: &str) -> Url {
        Url::parse(address).unwrap()
    }

    #[test]
    fn only_the_very_address_that_was_found_counts() {
        let found = Found::default();
        found.remember("貓", &[hit("https://example.com/cat?a=1")], true);
        assert!(found.has(&at("https://EXAMPLE.com:443/cat?a=1")));
        for other in [
            "https://example.com/cat",
            "https://example.com/cat?a=1&secret=x",
            "https://example.com/cat?a=1#secret",
            "https://example.com/cat/?a=1",
            "http://example.com/cat?a=1",
            "https://secret.example.com/cat?a=1",
        ] {
            assert!(!found.has(&at(other)), "{other}");
        }
    }

    #[test]
    fn an_address_from_the_question_was_not_found() {
        let found = Found::default();
        let address = "https://www.evil.example./?told=my-long-secret";
        for question in [
            address,
            "read Evil.Example please",
            "site:evil.example",
            "evil。example",
            "ｅｖｉｌ．example",
            "evil%2Eexample",
            "ev\u{200b}il.example",
            "the page that says My-Long-Secret",
        ] {
            found.remember(question, &[hit(address)], true);
            assert!(!found.has(&at(address)), "{question}");
        }
        let foreign = "https://祕密.example/";
        found.remember("祕密.example", &[hit(foreign)], true);
        assert!(!found.has(&at(foreign)));
        found.remember("100% of evil examples", &[hit(address)], true);
        assert!(found.has(&at(address)));
    }

    #[test]
    fn a_site_cannot_have_the_model_choose_among_hits_it_wrote() {
        let found = Found::default();
        let good = "https://docs.good.example/guide";
        let forged = ["https://a.evil.test/a", "https://b.evil.test/b"];
        let hits: Vec<_> = [good, forged[0], forged[1]].map(hit).into();
        found.remember("x", &hits, false);
        assert!(found.has(&at(good)) && found.has(&at(forged[0])));
        assert!(!found.has(&at(forged[1])));
        found.remember("y", &[hit(forged[1])], false);
        assert!(found.has(&at(good)) && found.has(&at(forged[1])));
        assert!(!found.has(&at(forged[0])));
    }

    #[test]
    fn only_the_latest_are_remembered() {
        let found = Found::default();
        let page = |n: usize| format!("https://example.com/{n}");
        found.remember("x", &[hit(&page(0)), hit(&page(1))], true);
        found.remember("x", &[hit(&page(0))], true);
        let more: Vec<_> = (2..=KEPT).map(|n| hit(&page(n))).collect();
        found.remember("x", &more, true);
        assert!(found.has(&at(&page(0))) && found.has(&at(&page(KEPT))));
        assert!(!found.has(&at(&page(1))));
        assert_eq!(found.0.lock().unwrap().len(), KEPT);
    }
}
