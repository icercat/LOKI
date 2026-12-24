//! Characters that a person cannot see, or that make a text look like another.

use std::fmt::Write as _;

/// Controls, and marks that turn or hide text.
pub fn is_deceiving(char: char) -> bool {
    (char.is_control() && !matches!(char, '\n' | '\t'))
        || matches!(char,
            '\u{00ad}' | '\u{034f}' | '\u{061c}' | '\u{115f}' | '\u{1160}' | '\u{17b4}' | '\u{17b5}'
            | '\u{180b}'..='\u{180f}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}'
            | '\u{2060}'..='\u{206f}' | '\u{3164}' | '\u{fe00}'..='\u{fe0f}' | '\u{feff}'
            | '\u{ffa0}' | '\u{fff9}'..='\u{fffb}' | '\u{1d173}'..='\u{1d17a}'
            | '\u{e0000}'..='\u{e0fff}')
}

/// Roughly: the blocks that pictures in a text come from.
fn is_emoji(char: char) -> bool {
    matches!(char, '\u{a9}' | '\u{ae}' | '\u{203c}' | '\u{2049}' | '\u{2122}' | '\u{2139}'
        | '\u{2190}'..='\u{21ff}' | '\u{2300}'..='\u{23ff}' | '\u{25a0}'..='\u{27bf}'
        | '\u{2934}'..='\u{2935}' | '\u{2b00}'..='\u{2bff}' | '\u{3030}' | '\u{303d}'
        | '\u{3297}' | '\u{3299}' | '\u{1f000}'..='\u{1faff}')
}

/// The text with everything hidden in it spelled out, such as `<U+202E>`.
/// What only holds an emoji together stays, or nobody could read those.
pub(super) fn spelled_out(line: &str) -> String {
    const JOINER: char = '\u{200d}';
    const IN_COLOUR: char = '\u{fe0f}';
    const KEY: char = '\u{20e3}';
    let mut shown = String::with_capacity(line.len());
    let mut chars = line.chars().peekable();
    // The last character that was not a mark on an emoji.
    let mut base = ' ';
    while let Some(char) = chars.next() {
        let next = chars.peek().copied().unwrap_or(' ');
        let belongs = match char {
            JOINER => is_emoji(base) && is_emoji(next),
            IN_COLOUR => is_emoji(base) || next == KEY,
            _ => !is_deceiving(char),
        };
        if belongs {
            shown.push(char);
        } else {
            let _ = write!(shown, "<U+{:04X}>", u32::from(char));
        }
        if char != IN_COLOUR || !belongs {
            base = char;
        }
    }
    shown
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_hides_is_spelled_out_and_emoji_stay_whole() {
        for plain in [
            "\tlet a = \"é 中文\u{3000}한\"; ",
            "👨\u{200d}👩\u{200d}👧 ❤\u{fe0f}\u{200d}🔥 👩🏽\u{200d}💻 1\u{fe0f}\u{20e3} 🇹🇼",
        ] {
            assert_eq!(spelled_out(plain), plain);
        }
        for (hidden, shown) in [
            ("a\u{202e}b", "a<U+202E>b"),
            ("a\u{200d}b", "a<U+200D>b"),
            ("❤\u{200d}\u{200d}🔥", "❤<U+200D><U+200D>🔥"),
            ("❤\u{fe0f}\u{fe0f}\u{fe0e}", "❤\u{fe0f}\u{fe0f}<U+FE0E>"),
            ("a\u{fe0f}", "a<U+FE0F>"),
            ("\u{e0041}\r\u{7f}", "<U+E0041><U+000D><U+007F>"),
        ] {
            assert_eq!(spelled_out(hidden), shown);
        }
    }
}
