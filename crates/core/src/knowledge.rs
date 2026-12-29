//! Searchable reference material. Only seeding reads the bundled game guides.
//! A chat turn can use only the rows its host still has.

use std::collections::HashSet;

use crate::{games, store::Knowledge};

/// The first three groups retain every old memory import byte for byte.
/// The store uses exact equality to migrate facts, including their punctuation.
pub fn game_groups() -> Vec<(String, Vec<String>)> {
    let mut groups = Vec::new();
    for id in ["hsr", "hsr-portraits", "genshin"] {
        let mut notes = games::memory_notes(id).expect("bundled game notes");
        if let Some(background) = games::background(id) {
            notes.extend(background);
        }
        groups.push((id.to_owned(), notes));
    }
    for (id, title) in [("hsr", "星穹鐵道"), ("genshin", "原神")] {
        let rules = games::draw_rules(id).expect("bundled draw notes");
        let note = format!("【{title}・抽卡辨識】{rules}｜{}", games::DRAW_GUIDE);
        groups.push((format!("{id}-draws"), vec![note]));
    }
    groups
}

fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| !c.is_ascii_alphanumeric() && c != '.')
        .map(|word| word.trim_matches('.'))
        // Ignore isolated day/month numbers in the provenance header. Keep
        // version numbers (4.8), acronyms (AI), and model names (Q4).
        .filter(|word| word.len() >= 2 && word.bytes().any(|b| !b.is_ascii_digit()))
}

fn han(c: char) -> bool {
    matches!(c, '\u{3400}'..='\u{9fff}' | '\u{f900}'..='\u{faff}' | '\u{20000}'..='\u{323af}')
}

/// Adjacent Han characters are useful even when a sentence has no spaces.
/// Never combine characters on opposite sides of punctuation.
fn pairs(text: &str) -> impl Iterator<Item = &str> {
    text.char_indices().filter_map(move |(at, first)| {
        if !han(first) {
            return None;
        }
        let next = at + first.len_utf8();
        let second = text[next..].chars().next()?;
        han(second).then(|| &text[at..next + second.len_utf8()])
    })
}

#[rustfmt::skip]
fn common(term: &str) -> bool {
    matches!(term,
        "the" | "to" | "of" | "and" | "or" | "in" | "is" | "it" | "on" | "at" | "as"
        | "are" | "an" | "for" | "do" | "does" | "my" | "me" | "you" | "can" | "this"
        | "that" | "what" | "which" | "where" | "who" | "how" | "why" | "tell" | "about"
        | "please" | "with" | "from" | "your" | "was" | "will" | "some" | "when" | "would"
        | "請問" | "可以" | "幫我" | "告訴" | "訴我" | "怎麼" | "如何" | "什麼" | "一下"
        | "這個" | "那個" | "這是" | "是誰" | "哪些" | "有什" | "有沒" | "沒有" | "知道"
        | "今天" | "現在" | "這裡" | "我們" | "他們" | "一個" | "想問" | "有關" | "相關"
        | "關於" | "介紹" | "資料" | "遊戲" | "問題" | "角色" | "自己" | "裡面" | "可能"
    )
}

// Game and topic labels are scored separately, otherwise every paragraph
// with the same header would match a question about one particular chapter.
#[rustfmt::skip]
const LABELS: &[&str] = &[
    "阿哈", "真珠", "星穹", "穹鐵", "鐵道", "穹铁", "铁道", "星鐵", "星铁", "原神",
    "hsr", "honkai", "genshin", "主線", "外觀",
];

#[rustfmt::skip]
const RAIL_DRAWS: &[&str] = &[
    "躍遷", "跃迁", "光錐", "光锥", "星軌專票", "星軌通票", "light cone", "star rail pass",
];
#[rustfmt::skip]
const GENSHIN_DRAWS: &[&str] = &[
    "祈願", "祈愿", "糾纏之緣", "相遇之緣", "intertwined fate", "acquaint fate",
];

fn has(text: &str, terms: &[&str]) -> bool {
    terms.iter().any(|&term| text.contains(term))
}

fn matches_alias(text: &str, alias: &str, context: bool) -> bool {
    if !alias.is_ascii() {
        let ambiguous = matches!(alias, "阿哈" | "真珠" | "鯊魚妹");
        return (!ambiguous || context || text == alias) && text.contains(alias);
    }
    let lower = alias.to_ascii_lowercase();
    (context || text == lower || alias.contains(' '))
        && text.match_indices(lower.as_str()).any(|(at, _)| {
            let edge = |c: char| !c.is_ascii_alphanumeric();
            text[..at].chars().next_back().is_none_or(edge)
                && text[at + alias.len()..].chars().next().is_none_or(edge)
        })
}

struct Query<'a> {
    text: &'a str,
    terms: HashSet<&'a str>,
    rail: bool,
    genshin: bool,
    draws: bool,
    portraits: bool,
    names: Vec<&'static str>,
    story: bool,
    overview: bool,
    literal: bool,
}

impl<'a> Query<'a> {
    fn new(text: &'a str) -> Self {
        let english: HashSet<_> = words(text).collect();
        let any = |choices: &[&str]| choices.iter().any(|word| english.contains(*word));
        let warp = has(text, RAIL_DRAWS);
        let wish = has(text, GENSHIN_DRAWS);
        let rail = warp || games::mentioned("hsr", text);
        let genshin = wish || games::mentioned("genshin", text);
        let draws = warp
            || wish
            || has(text, &["抽卡", "十連", "單抽", "卡池", "雙金"])
            || ((rail || genshin) && has(text, &["保底", "抽到"]))
            || english.contains("gacha")
            || ((rail || genshin)
                && any(&[
                    "draw", "draws", "wish", "wishes", "warp", "warps", "pull", "pulls", "banner",
                    "pity",
                ]));
        let portraits = has(text, &["外觀", "長相", "認人", "髮型", "髮色", "頭髮"])
            || has(
                text,
                &[
                    "長怎樣",
                    "長什麼樣",
                    "這是誰",
                    "抽到誰",
                    "look like",
                    "who is this",
                ],
            )
            || (!draws && text.contains("辨識"))
            || any(&["appearance", "portrait", "portraits", "hair", "outfit"]);
        let names = games::portrait_aliases()
            .filter_map(|aliases| {
                let named = aliases
                    .split('｜')
                    .any(|alias| matches_alias(text, alias, rail || portraits));
                named.then(|| aliases.split('｜').next().unwrap_or(aliases))
            })
            .collect();
        let story = has(text, &["主線", "劇情", "故事", "章節"])
            || any(&["story", "quest", "quests", "lore"]);
        let star_rail = has(text, &["star rail", "star-rail"]);
        let terms: HashSet<_> = english
            .into_iter()
            .chain(pairs(text))
            .filter(|term| !common(term) && !LABELS.contains(term))
            .filter(|&term| !(star_rail && matches!(term, "star" | "rail")))
            .filter(|&term| !(genshin && term == "impact"))
            .collect();
        let overview = terms.is_empty()
            || (rail && genshin)
            || has(text, &["介紹", "故事起點", "背景", "世界觀"])
            || has(text, &["overview", "background"]);
        Self {
            text,
            terms,
            rail,
            genshin,
            draws,
            portraits,
            names,
            story,
            overview,
            literal: text.chars().count() >= 2 && text.chars().all(han) && !common(text),
        }
    }

    fn score(&self, item: &Knowledge) -> usize {
        let source = item.source.as_str();
        let rail = matches!(source, "hsr" | "hsr-portraits" | "hsr-draws");
        let genshin = matches!(source, "genshin" | "genshin-draws");
        if (rail && self.genshin && !self.rail) || (genshin && self.rail && !self.genshin) {
            return 0;
        }
        let text = item.text.to_ascii_lowercase();
        let about_game = (rail && self.rail) || (genshin && self.genshin);
        let topic = match source {
            "hsr-portraits" if !self.names.is_empty() => {
                let name = text
                    .strip_prefix("【星穹鐵道・角色外觀】")
                    .and_then(|s| s.split_once('｜'))
                    .map(|(name, _)| name);
                if !name.is_some_and(|name| self.names.contains(&name)) {
                    return 0;
                }
                100
            }
            "hsr-portraits"
                if self.portraits
                    && (self.rail || matches!(self.text, "外觀" | "角色外觀" | "portraits")) =>
            {
                20
            }
            "hsr-draws" | "genshin-draws" if self.draws => 30,
            "hsr" | "genshin"
                if (about_game || matches!(self.text, "主線" | "遊戲主線"))
                    && self.story
                    && text.starts_with("【遊戲主線") =>
            {
                8
            }
            "hsr" | "genshin"
                if self.overview
                    && about_game
                    && text.contains("・故事起點】")
                    && !self.draws
                    && !self.portraits
                    && self.names.is_empty() =>
            {
                2
            }
            _ => 0,
        };
        let hits: HashSet<_> = words(&text)
            .chain(pairs(&text))
            .filter(|term| self.terms.contains(*term))
            // Ordinary desktop and conversation vocabulary also occurs in the
            // game guides. It is not enough to bring those guides into chat.
            .filter(|&term| {
                !(rail || genshin)
                    || about_game
                    || self.draws
                    || !matches!(
                        term,
                        "故事"
                            | "結果"
                            | "畫面"
                            | "看畫"
                            | "介面"
                            | "名稱"
                            | "確認"
                            | "內容"
                            | "看到"
                            | "使用"
                            | "歷史"
                            | "紀錄"
                            | "保底"
                            | "抽到"
                            | "時間"
                            | "出現"
                            | "背景"
                            | "動畫"
                            | "按鈕"
                            | "目標"
                    )
            })
            .collect();
        if source == "hsr-portraits"
            && (!self.rail || self.draws)
            && !self.portraits
            && self.names.is_empty()
            && hits.len() < 2
        {
            return 0;
        }
        // Do not let repeated words or boilerplate outrank an exact subject.
        let lexical = hits
            .iter()
            .map(|term| if term.is_ascii() { 8 } else { 4 })
            .sum::<usize>();
        let literal = !rail && !genshin && self.literal;
        let exact = (literal || !hits.is_empty()) && text.contains(self.text);
        topic + lexical + if exact { 40 } else { 0 }
    }
}

/// Empty queries preserve the store's ordering for browsing. Ties keep that
/// order too. Chat has its own tighter limit independent of list pagination.
pub fn search<'a>(items: &'a [Knowledge], query: &str) -> Vec<&'a Knowledge> {
    let query = query.trim();
    if query.is_empty() {
        return items.iter().collect();
    }
    ranked(items, query)
        .into_iter()
        .map(|(_, item)| item)
        .collect()
}

fn ranked<'a>(items: &'a [Knowledge], query: &str) -> Vec<(usize, &'a Knowledge)> {
    let lower = query
        .chars()
        .take(500)
        .collect::<String>()
        .to_ascii_lowercase();
    let query = Query::new(&lower);
    let mut found: Vec<_> = items
        .iter()
        .filter_map(|item| {
            let score = query.score(item);
            (score > 0).then_some((score, item))
        })
        .collect();
    found.sort_by_key(|(score, _)| std::cmp::Reverse(*score));
    found
}

const MAX_NOTES: usize = 5;
const MAX_QUOTED_CHARS: usize = 1_200;
const OPEN: &str = "<knowledge>\n[";
const CLOSE: &str = "]\n</knowledge>";

/// Quote whole rows, never a partial JSON record. Metadata is not prompt material.
pub(crate) fn quotations(items: &[Knowledge], query: &str, max_chars: usize) -> String {
    let mut room = max_chars
        .min(MAX_QUOTED_CHARS)
        .saturating_sub(OPEN.len() + CLOSE.len());
    let query = query.trim();
    if query.is_empty() || room == 0 || items.is_empty() {
        return String::new();
    }
    let mut quotes = Vec::new();
    let found = ranked(items, query);
    let best = found.first().map_or(0, |&(score, _)| score);
    for (score, item) in found.into_iter().take(MAX_NOTES) {
        if score * 3 <= best {
            break;
        }
        let text = item.text.trim();
        if text.is_empty() || text.chars().count() > 500 {
            continue;
        }
        let quoted = serde_json::to_string(text)
            .expect("serializing a string")
            .replace('<', "\\u003c")
            .replace('>', "\\u003e")
            .replace('\u{2028}', "\\u2028")
            .replace('\u{2029}', "\\u2029");
        let size = quoted.chars().count() + 1;
        if size <= room {
            room -= size;
            quotes.push(quoted);
        }
    }
    if quotes.is_empty() {
        return String::new();
    }
    format!("{OPEN}{}{CLOSE}", quotes.join(","))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note(source: &str, text: &str) -> Knowledge {
        Knowledge {
            id: crate::new_id(),
            text: text.into(),
            source: source.into(),
            created_at: 0,
        }
    }

    fn library() -> Vec<Knowledge> {
        game_groups()
            .into_iter()
            .flat_map(|(id, texts)| texts.into_iter().map(move |text| note(&id, &text)))
            .collect()
    }

    #[test]
    fn seeds_preserve_every_legacy_note_and_both_draw_guides() {
        let groups = game_groups();
        let keys: Vec<_> = groups.iter().map(|(id, _)| id.as_str()).collect();
        assert_eq!(
            keys,
            [
                "hsr",
                "hsr-portraits",
                "genshin",
                "hsr-draws",
                "genshin-draws"
            ]
        );
        let mut seen = HashSet::new();
        for (id, texts) in &groups {
            assert!(!texts.is_empty());
            for text in texts {
                assert!((1..=500).contains(&text.chars().count()));
                assert_eq!(text, text.trim());
                assert!(!text.contains("https://"));
                assert!(seen.insert(text));
            }
            if let Some(game) = id.strip_suffix("-draws") {
                assert!(
                    texts
                        .iter()
                        .any(|s| s.contains(games::draw_rules(game).unwrap()))
                );
            } else {
                let old = games::memory_notes(id).unwrap();
                assert_eq!(old.len(), if id == "hsr-portraits" { 5 } else { 3 });
                for original in old {
                    assert!(texts.contains(&original));
                }
            }
        }
    }

    #[test]
    fn searches_chapters_and_draws_without_crossing_games() {
        let rows = library();
        for (query, source, subject) in [
            ("星鐵 4.8 的憶泡電影院發生什麼？", "hsr", "米哈伊爾"),
            ("原神 7.3 的槲寄生計畫", "genshin", "第三降臨者"),
            ("貝洛伯格", "hsr", "布洛妮婭"),
            ("星軌專票", "hsr-draws", "限定躍遷"),
            ("Honkai: Star Rail warp", "hsr-draws", "光錐"),
            ("Genshin Impact wishes", "genshin-draws", "祈願"),
            ("原神糾纏之緣怎麼用", "genshin-draws", "相遇之緣"),
        ] {
            let matches = search(&rows, query);
            assert_eq!(matches[0].source, source, "{query}");
            assert!(matches[0].text.contains(subject), "{query}");
        }
        let both = quotations(&rows, "星鐵跟原神有什麼差別？", 1200);
        assert!(both.contains("星穹列車") && both.contains("提瓦特"));
        assert!(!both.contains("抽卡辨識"));
    }

    #[test]
    fn aliases_select_stored_portraits_and_deletion_has_no_static_fallback() {
        let mut rows = library();
        for query in ["艾莲的頭髮是什麼顏色？", "HSR Ellen Joe", "艾蓮・喬"] {
            let quotes = quotations(&rows, query, 1200);
            assert!(quotes.contains("鯊魚尾巴") && !quotes.contains("麥克風"));
        }
        let all = quotations(&rows, "星鐵這是誰？", 1200);
        assert!(all.contains("真珠") && all.contains("知更鳥") && all.contains("耀嘉音"));
        assert!(quotations(&rows, "HSR Robin", 1200).contains("向日葵"));
        for query in [
            "阿哈哈哈，真珠耳環",
            "今天想玩遊戲",
            "幫我看畫面",
            "請給我一個故事",
            "D2 槽",
            "robinson",
            "what is the weather?",
        ] {
            assert!(search(&rows, query).is_empty(), "{query}");
        }
        rows.retain(|r| !r.text.contains("鯊魚尾巴"));
        assert!(quotations(&rows, "星鐵 Ellen Joe 外觀", 1200).is_empty());
        assert!(quotations(&[], "星穹鐵道", 1200).is_empty());
    }

    #[test]
    fn browsing_and_chat_have_separate_limits() {
        let rows: Vec<_> = (1..=60)
            .map(|n| note("manual", &format!("Loki 安裝指南 {n}")))
            .collect();
        assert_eq!(search(&rows, "  "), rows.iter().collect::<Vec<_>>());
        assert_eq!(search(&rows, "LOKI").len(), 60);
        assert!(quotations(&rows, "  ", 1200).is_empty());
        assert_eq!(
            quotations(&rows, "LOKI", 1200).matches("安裝指南").count(),
            MAX_NOTES
        );
        assert!(quotations(&rows, "安裝", 2).is_empty());
        let long: Vec<_> = (1..=5)
            .map(|n| note("manual", &format!("SSD {n} {}", "甲".repeat(490))))
            .collect();
        let quotes = quotations(&long, "SSD", usize::MAX);
        assert_eq!(quotes.matches("SSD").count(), 2);
        assert!(quotes.chars().count() <= MAX_QUOTED_CHARS);
    }

    #[test]
    fn prefers_specific_terms_over_repetition_or_a_partial_english_word() {
        let rows = [
            note("manual", "Rust Rust Rust"),
            note("manual", "信任設定 trust"),
            note("manual", "Rust 編譯環境的安裝方式"),
        ];
        assert_eq!(
            search(&rows, "如何安裝 RUST 編譯環境？"),
            [&rows[2], &rows[0]]
        );
        assert_eq!(search(&rows, "Rust"), [&rows[0], &rows[2]]);
        assert!(search(&rows, "the").is_empty());
    }
}
