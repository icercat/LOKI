//! Shows a long text piece by piece, and says how to go on.

use serde::{Deserialize, Deserializer, de::Error};
use serde_json::Value;

use crate::tools::PIECE_CHARS;

const NOTE_CHARS: usize = 160;

/// Small models write numbers as text now and then.
pub(super) fn number<'de, D: Deserializer<'de>>(given: D) -> Result<Option<usize>, D::Error> {
    let number = match Value::deserialize(given)? {
        Value::Null => return Ok(None),
        Value::Number(number) => number.as_f64(),
        Value::String(text) if text.trim().is_empty() => return Ok(None),
        Value::String(text) => text.trim().parse().ok(),
        _ => None,
    };
    number
        .filter(|number: &f64| *number >= 0.0)
        .map(|number| Some(number as usize))
        .ok_or_else(|| D::Error::custom("offset and skip: must be numbers, such as 121"))
}

fn part(line: &str, skip: usize, room: usize) -> String {
    line.chars().skip(skip).take(room).collect()
}

/// From line `offset` on, counted from 1, without the first `skip` characters
/// of that line.
pub(super) fn page(text: &str, offset: usize, skip: usize) -> Result<String, String> {
    let lines: Vec<&str> = text.lines().collect();
    let (first, count) = (offset.max(1), lines.len());
    if text.trim().is_empty() {
        return Ok("(the file is empty)".into());
    }
    if first > count {
        return Err(format!("offset: the file has only {count} lines"));
    }
    let room = PIECE_CHARS - NOTE_CHARS;
    let start = lines[first - 1];
    let length = start.chars().count();
    if length.saturating_sub(skip) > room {
        let end = skip + room;
        return Ok(format!(
            "{}\n[line {first} of {count}, characters {}-{end} of {length}; continue with \
             offset={first}, skip={end}]",
            part(start, skip, room),
            skip + 1,
        ));
    }
    let mut shown = part(start, skip, room);
    let mut used = shown.chars().count();
    let mut last = first;
    for line in &lines[first..] {
        used += line.chars().count() + 1;
        if used > room {
            break;
        }
        shown.push('\n');
        shown.push_str(line);
        last += 1;
    }
    if last < count {
        let next = last + 1;
        shown.push_str(&format!(
            "\n[lines {first}-{last} of {count}; continue with offset={next}]"
        ));
    } else if first > 1 {
        shown.push_str(&format!("\n[lines {first}-{last} of {count}, the end]"));
    }
    Ok(shown)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Follows the notes to the end, the way a model would.
    fn read_through(text: &str) -> (Vec<String>, String) {
        let after = |note: &str, name: &str| -> Option<usize> {
            let rest = note.split(name).nth(1)?;
            let digits = rest.split(|char: char| !char.is_ascii_digit()).next()?;
            digits.parse().ok()
        };
        let (mut pages, mut whole) = (Vec::new(), String::new());
        let (mut offset, mut skip) = (1, 0);
        loop {
            let shown = page(text, offset, skip).unwrap();
            assert!(shown.chars().count() <= PIECE_CHARS);
            let note = shown.rsplit('\n').next().unwrap().to_owned();
            pages.push(shown.clone());
            if !note.starts_with("[line") {
                whole.push_str(&shown);
                return (pages, whole);
            }
            whole.push_str(shown.strip_suffix(&note).unwrap().trim_end_matches('\n'));
            let Some(next) = after(&note, "offset=") else {
                return (pages, whole);
            };
            (offset, skip) = (next, after(&note, "skip=").unwrap_or(0));
            if skip == 0 {
                whole.push('\n');
            }
        }
    }

    #[test]
    fn a_short_text_comes_whole_and_without_a_note() {
        assert_eq!(page("a\r\nb\n", 0, 0).unwrap(), "a\nb");
        assert_eq!(page("a\nb", 2, 0).unwrap(), "b\n[lines 2-2 of 2, the end]");
        assert!(page("a\nb", 3, 0).unwrap_err().contains("only 2 lines"));
        assert_eq!(page("", 1, 0).unwrap(), "(the file is empty)");
    }

    #[test]
    fn following_the_notes_shows_everything_once() {
        let many: Vec<_> = (1..=900).map(|n| format!("第 {n} 行的內容")).collect();
        let (pages, whole) = read_through(&many.join("\n"));
        assert!(pages[0].contains("of 900; continue with offset="));
        assert_eq!(whole, many.join("\n"));

        // A line that would never fit still makes progress.
        let long = format!("head\n{}\ntail", "長".repeat(20_000));
        let (pages, whole) = read_through(&long);
        assert!(pages.len() < 7);
        assert_eq!(whole, long);
    }

    #[test]
    fn a_number_may_come_as_text() {
        #[derive(Deserialize)]
        struct Asked(#[serde(deserialize_with = "number")] Option<usize>);
        let read = |json: &str| serde_json::from_str::<Asked>(json).map(|asked| asked.0);
        assert_eq!(read("121").unwrap(), Some(121));
        assert_eq!(read("\" 121 \"").unwrap(), Some(121));
        assert_eq!(read("null").unwrap(), None);
        assert!(read("\"two\"").is_err() && read("-1").is_err());
    }
}
