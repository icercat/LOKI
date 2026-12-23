//! Compares wording, not meaning. Needs no model and no network.

use std::collections::HashMap;

use async_trait::async_trait;
use loki_core::slots::{EmbedError, Embedder, Purpose};

const DIMENSIONS: usize = 1024;
/// Every remembered exchange carries these as labels, so they tell nothing.
const LABELS: [&str; 2] = ["user", "assistant"];
/// Words that appear in questions about anything.
const COMMON: &[&str] = &[
    "a", "an", "the", "and", "is", "are", "was", "to", "of", "in", "it", "i", "you", "me", "my",
    "do", "what", "when", "how", "什麼", "怎麼", "可以", "一下", "這個", "那個", "使用", "用者",
];
/// Single characters that say nothing without their neighbours.
const COMMON_CHARS: &str = "好的了是我你他她它們在有和就不都一個上也很到說要去會著沒看好這那嗎呢吧啊\
什麼怎可以下為與或及把被讓給從對用者使幫請想能誰哪幾多少大小中之其而但還再只最每";
/// A shared character counts for less than a shared pair.
const CHAR_WEIGHT: f32 = 0.6;

#[derive(Debug, Default, Clone, Copy)]
pub struct Lexical;

/// FNV-1a: the same on every computer and in every version, unlike the
/// standard library's hasher.
fn hash(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// Words for scripts with spaces; single characters and pairs for those without.
fn terms(text: &str) -> Vec<String> {
    let lower = text.to_lowercase();
    let mut terms = Vec::new();
    for run in lower.split(|c: char| !c.is_alphanumeric()) {
        let mut rest = run;
        while let Some(first) = rest.chars().next() {
            let end = rest
                .find(|c: char| c.is_ascii() != first.is_ascii())
                .unwrap_or(rest.len());
            let (part, next) = rest.split_at(end);
            if first.is_ascii() {
                terms.push(part.to_owned());
            } else {
                let chars: Vec<char> = part.chars().collect();
                terms.extend(chars.windows(2).map(String::from_iter));
                terms.extend(
                    chars
                        .iter()
                        .filter(|c| !COMMON_CHARS.contains(**c))
                        .map(char::to_string),
                );
            }
            rest = next;
        }
    }
    terms.retain(|term| !LABELS.contains(&term.as_str()) && !COMMON.contains(&term.as_str()));
    terms
}

fn vector(text: &str) -> Vec<f32> {
    let mut counts: HashMap<String, f32> = HashMap::new();
    for term in terms(text) {
        *counts.entry(term).or_default() += 1.0;
    }
    let mut vector = vec![0.0; DIMENSIONS];
    for (term, count) in counts {
        let is_char = term.chars().nth(1).is_none();
        let weight = if is_char { CHAR_WEIGHT } else { 1.0 };
        let hash = hash(&term);
        let sign = if hash >> 63 == 0 { 1.0 } else { -1.0 };
        vector[(hash % DIMENSIONS as u64) as usize] += sign * weight * (1.0 + count.ln());
    }
    vector
}

#[async_trait]
impl Embedder for Lexical {
    fn id(&self) -> String {
        "lexical".into()
    }

    fn min_score(&self) -> f32 {
        0.1
    }

    async fn embed(&self, texts: &[String], _: Purpose) -> Result<Vec<Vec<f32>>, EmbedError> {
        Ok(texts.iter().map(|text| vector(text)).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_chinese_and_keeps_words_whole() {
        assert_eq!(terms("我養貓Mochi"), ["我養", "養貓", "養", "貓", "mochi"]);
        assert_eq!(terms("User: 茶\nAssistant: tea"), ["茶", "tea"]);
        assert!(terms("  ？!").is_empty());
    }
}
