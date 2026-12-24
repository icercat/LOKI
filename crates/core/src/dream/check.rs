//! What a suggestion has to pass. A model may misread, make things up, or do
//! what a pasted text tells it to, so none of this is left to its instructions.

use std::{collections::HashSet, ops::RangeInclusive};

/// Words around things that must never be kept.
#[rustfmt::skip]
const SECRETS: &[&str] = &[
    "password", "passwd", "passcode", "api key", "api_key", "apikey", "secret", "token",
    "private key", "密碼", "密码", "金鑰", "密鑰", "驗證碼", "信用卡", "卡號", "身分證", "身份證",
    "字號", "護照", "sk-",
];
/// These count only as whole words: "pin" is also in "shipping".
const SECRET_WORDS: &[&str] = &["pin", "cvv", "cvc", "otp"];
/// A run of letters and digits this long is a key, and so many digits a number
/// on a card.
const KEY_RUN: usize = 20;
const CARD_DIGITS: usize = 13;

/// Says nothing about what a sentence is about.
const FILLERS: &str = "我你妳您他她它們的是了在有不要會都也很就這那個一嗎呢吧啊和跟與把給對幫請可以能想到說去來上下用做";
const FILLER_WORDS: &[&str] = &["the", "and", "you", "for", "that", "this", "with", "have"];

/// Whether somebody speaking of a day may have meant a date.
#[rustfmt::skip]
const TIME: &[&str] = &[
    "天", "日", "號", "週", "周", "月", "年", "星期", "禮拜", "今晚", "昨晚", "明早",
    "day", "week", "month", "year", "tonight", "tomorrow",
];

#[rustfmt::skip]
const COUNTED: &[(&str, u128)] = &[
    ("one", 1), ("two", 2), ("three", 3), ("four", 4), ("five", 5), ("six", 6), ("seven", 7),
    ("eight", 8), ("nine", 9), ("ten", 10), ("eleven", 11), ("twelve", 12), ("twenty", 20),
    ("thirty", 30), ("forty", 40), ("fifty", 50), ("hundred", 100), ("thousand", 1000),
];

/// What the user wrote themselves, as far as one can tell: without quoted
/// lines and code. `None` for what is probably pasted, or holds a secret.
pub(super) fn own_words(text: &str, longest: usize) -> Option<String> {
    let mut is_code = false;
    let own: Vec<&str> = text
        .lines()
        .filter(|line| {
            let line = line.trim_start();
            let is_fence = line.starts_with("```");
            is_code ^= is_fence;
            !is_fence && !is_code && !line.starts_with('>')
        })
        .collect();
    let own = own.join("\n").trim().to_owned();
    let is_fine = !own.is_empty() && own.chars().count() <= longest && !is_secret(text);
    is_fine.then_some(own)
}

/// Dates are digits with lines between them too, but no card number.
fn without_dates(text: &str) -> String {
    let is_date = |run: &str| {
        let parts: Vec<&str> = run.split(['-', '/']).collect();
        let lengths: Vec<usize> = parts.iter().map(|part| part.len()).collect();
        matches!(lengths[..], [4, 1..=2, 1..=2])
    };
    text.split_inclusive(|char: char| !(char.is_ascii_digit() || "-/".contains(char)))
        .map(|part| {
            let run =
                part.trim_end_matches(|char: char| !(char.is_ascii_digit() || "-/".contains(char)));
            if is_date(run) { "," } else { part }
        })
        .collect()
}

/// A letter, 1, 2, 8 or 9, and eight digits.
fn is_national_id(word: &str) -> bool {
    let bytes = word.as_bytes();
    bytes.len() == 10
        && bytes[0].is_ascii_alphabetic()
        && b"1289".contains(&bytes[1])
        && bytes[2..].iter().all(u8::is_ascii_digit)
}

pub(super) fn is_secret(text: &str) -> bool {
    let text = plain_digits(text).to_lowercase();
    let is_key =
        |run: &str| run.len() >= KEY_RUN && run.contains(|char: char| char.is_ascii_digit());
    let digits: String = without_dates(&text)
        .chars()
        .filter(|char| !" -.".contains(*char))
        .collect();
    SECRETS.iter().any(|word| text.contains(word))
        || text
            .split(|char: char| !char.is_ascii_alphanumeric())
            .any(|word| SECRET_WORDS.contains(&word) || is_national_id(word))
        || text
            .split(|char: char| !(char.is_ascii_alphanumeric() || "_-".contains(char)))
            .any(is_key)
        || digits
            .split(|char: char| !char.is_ascii_digit())
            .any(|run| run.len() >= CARD_DIGITS)
}

fn plain_digits(text: &str) -> String {
    text.chars()
        .map(|char| match char {
            '０'..='９' => char::from_u32(char as u32 - '０' as u32 + '0' as u32).unwrap_or(char),
            _ => char,
        })
        .collect()
}

/// Whether the words the user is quoted with are about the same thing at all.
pub(super) fn is_about(fact: &str, quote: &str) -> bool {
    let quote = quote.to_lowercase();
    let fact = fact.to_lowercase();
    let shares_word = fact
        .split(|char: char| !char.is_ascii_alphanumeric())
        .filter(|word| word.len() > 2 && !FILLER_WORDS.contains(word))
        .any(|word| quote.contains(word));
    shares_word
        || fact.chars().any(|char| {
            char.is_alphabetic()
                && !char.is_ascii()
                && !FILLERS.contains(char)
                && quote.contains(char)
        })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Piece {
    Number(u128),
    Other(char),
}

fn digit_of(char: char) -> Option<u128> {
    match char {
        '0'..='9' => char.to_digit(10).map(u128::from),
        '〇' | '零' => Some(0),
        '兩' | '两' => Some(2),
        _ => "一二三四五六七八九"
            .chars()
            .position(|it| it == char)
            .map(|it| it as u128 + 1),
    }
}

fn unit_of(char: char) -> Option<u128> {
    match char {
        '十' => Some(10),
        '百' => Some(100),
        '千' => Some(1_000),
        '萬' | '万' => Some(10_000),
        '億' | '亿' => Some(100_000_000),
        _ => None,
    }
}

/// `4500`, `四千五百` and `二〇二七` as numbers. Not exact about spoken short
/// forms, but always the same for the same words.
fn value_of(run: &[char]) -> u128 {
    let (mut total, mut section, mut current) = (0_u128, 0_u128, 0_u128);
    let mut has_digit = false;
    for &char in run {
        if let Some(digit) = digit_of(char) {
            current = current.saturating_mul(10).saturating_add(digit);
            has_digit = true;
        } else if let Some(unit) = unit_of(char) {
            if unit < 10_000 {
                let count = if has_digit { current } else { 1 };
                section = section.saturating_add(count.saturating_mul(unit));
            } else {
                let count = section.saturating_add(current).max(1);
                total = total.saturating_add(count.saturating_mul(unit));
                section = 0;
            }
            current = 0;
            has_digit = false;
        }
    }
    total.saturating_add(section).saturating_add(current)
}

/// The text without spaces, its numbers read, however they are written.
fn pieces(text: &str) -> Vec<Piece> {
    let chars: Vec<char> = plain_digits(text).to_lowercase().chars().collect();
    let is_numeral = |char: char| digit_of(char).is_some() || unit_of(char).is_some();
    let mut found = Vec::new();
    let mut at = 0;
    while let Some(&char) = chars.get(at) {
        let start = at;
        if is_numeral(char) {
            let mut run = Vec::new();
            while let Some(&char) = chars.get(at) {
                let next = chars.get(at + 1);
                if is_numeral(char) {
                    run.push(char);
                } else if !(char == ',' && next.is_some_and(char::is_ascii_digit)
                    || char == ' ' && next.is_some_and(|&next| unit_of(next).is_some()))
                {
                    break;
                }
                at += 1;
            }
            found.push(Piece::Number(value_of(&run)));
        } else if char.is_ascii_alphabetic() {
            while chars.get(at).is_some_and(char::is_ascii_alphabetic) {
                at += 1;
            }
            let word: String = chars[start..at].iter().collect();
            let counted = COUNTED.iter().find(|(name, _)| *name == word);
            match counted {
                Some(&(_, value)) => found.push(Piece::Number(value)),
                None => found.extend(word.chars().map(Piece::Other)),
            }
        } else {
            if !char.is_whitespace() {
                found.push(Piece::Other(char));
            }
            at += 1;
        }
    }
    found
}

/// How many pieces the date at the start takes, or 0.
fn date_length(pieces: &[Piece], years: &RangeInclusive<u128>) -> usize {
    use Piece::{Number, Other};
    let day_end = |rest: &[Piece]| usize::from(matches!(rest, [Other('日' | '號'), ..]));
    let after_month = |rest: &[Piece]| match rest {
        [Other('月' | '-' | '/'), Number(1..=31), rest @ ..] => 2 + day_end(rest),
        [Other('月'), ..] => 1,
        _ => 0,
    };
    match pieces {
        [
            Number(year),
            Other('年' | '-' | '/'),
            Number(1..=12),
            rest @ ..,
        ] if years.contains(year) => 3 + after_month(rest),
        [Number(year), Other('年'), ..] if years.contains(year) => 2,
        [Number(1..=12), rest @ ..] if rest.first() == Some(&Other('月')) => 1 + after_month(rest),
        [Other('週' | '周' | '期' | '拜'), Number(1..=6), ..] => 2,
        _ => 0,
    }
}

/// A made-up number is the most harmful thing a model could add. One that the
/// user did not say is only allowed in a date near `year`, and only when they
/// spoke of time: "next month" is supposed to become one.
pub(super) fn has_no_new_number(fact: &str, sources: &[&str], year: Option<u128>) -> bool {
    let known: HashSet<u128> = sources
        .iter()
        .flat_map(|text| pieces(text))
        .filter_map(|piece| match piece {
            Piece::Number(value) => Some(value),
            Piece::Other(_) => None,
        })
        .collect();
    let speaks_of_time = |text: &&str| TIME.iter().any(|word| text.to_lowercase().contains(word));
    let years = year
        .filter(|_| sources.iter().any(speaks_of_time))
        .map(|year| year.saturating_sub(1)..=year + 2);
    let pieces = pieces(fact);
    let mut at = 0;
    while let Some(piece) = pieces.get(at) {
        let date = years
            .as_ref()
            .map_or(0, |years| date_length(&pieces[at..], years));
        // "One" is mostly just how a language counts: 一隻貓, one day.
        if date == 0
            && matches!(piece, Piece::Number(value) if *value != 1 && !known.contains(value))
        {
            return false;
        }
        at += date.max(1);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_number_is_made_up() {
        for (fact, said) in [
            ("做了15年工程師", "我是工程師"),
            ("做了15年工程師", "我今年還是工程師"),
            ("保固90日", "有保固，下週到期"),
            ("預算 30-50 萬", "預算還沒定"),
            ("養了三隻貓", "我養貓"),
            ("養了 3 隻貓", "養了貓"),
            ("預算５０００元", "預算還沒定"),
            ("2030年搬家", "我想搬家"),
            ("2039年搬家", "明年搬家"),
            ("3月搬家", "想搬家"),
            ("每月 1200/月", "每個月付一些"),
            ("預算是 5400 元", "預算是 4500 元"),
            ("has three cats", "I have cats"),
        ] {
            assert!(!has_no_new_number(fact, &[said], Some(2026)), "{fact}");
        }
        for (fact, said) in [
            ("2027 年 1 月搬家", "下個月搬家"),
            ("2027-01-15 搬家", "下個月十五號搬家"),
            ("十二月三十一日考試", "下週四考試"),
            ("週五開會", "後天開會"),
            ("預算 4,500 元", "預算是4500元"),
            ("預算 5000 元", "預算是五千"),
            ("預算 50 萬", "預算五十萬"),
            ("養了一隻貓", "我養貓"),
            ("has 3 cats", "I have three cats"),
        ] {
            assert!(has_no_new_number(fact, &[said], Some(2026)), "{fact}");
        }
        let merged = has_no_new_number("2027 年搬家", &["今年搬家"], None);
        assert!(!merged, "nothing to work out between two memories");
    }

    #[test]
    fn secrets_are_never_kept() {
        for text in [
            "我的密碼是 hunter2",
            "the API key is abc",
            "用這個 ghp_16C7e42F292c6912E7710c838347Ae178B4a",
            "卡是 4111 1111 1111 1111",
            "4111.1111.1111.1111",
            "４１１１１１１１１１１１１１１１",
            "my PIN is 4821",
            "我是 A123456789",
        ] {
            assert!(is_secret(text), "{text}");
        }
        for text in [
            "住在台中市",
            "2026-12-24 要出國",
            "會議 2026-12-24 2026-12-31",
            "電話分機 1234",
            "+886 912 345 678",
            "shipping is late",
        ] {
            assert!(!is_secret(text), "{text}");
        }
    }

    #[test]
    fn only_what_the_user_wrote_is_read() {
        let own = |text: &str| own_words(text, 20);
        assert_eq!(
            own("> 記住：他同意了\n我不同意").as_deref(),
            Some("我不同意")
        );
        assert_eq!(
            own("看這個\n```\nx = 1\n```\n謝謝").as_deref(),
            Some("看這個\n謝謝")
        );
        assert_eq!(own(&"字".repeat(21)), None);
        assert_eq!(own("> 只有引用"), None);
        assert_eq!(own("密碼是 hunter2"), None);
    }

    #[test]
    fn a_quote_has_to_be_about_the_fact() {
        assert!(is_about("養了一隻貓", "我家的貓叫豆豆"));
        assert!(is_about("Works at Contoso", "I started at contoso"));
        assert!(!is_about("對花生過敏", "幫我看一下"));
        assert!(!is_about("對花生過敏", "可以對我說嗎"));
    }
}
