//! Exact replacements of text, after the edit tool of the pi coding agent.

use serde::{Deserialize, Deserializer, de::Error};
use serde_json::Value;

const MAX_COMPARED: usize = 20_000;
const MAX_SHOWN_LINES: usize = 8;
const MAX_SHOWN_CHARS: usize = 1_200;
/// Less in common than this is no help.
const ALIKE: f64 = 0.5;

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub(super) struct Edit {
    #[serde(alias = "oldText", alias = "old_text", alias = "old_string")]
    pub old: String,
    #[serde(alias = "newText", alias = "new_text", alias = "new_string")]
    pub new: String,
}

/// One edit, a list, or either as text: models write all of these.
pub(super) fn edits<'de, D: Deserializer<'de>>(given: D) -> Result<Vec<Edit>, D::Error> {
    let shape =
        || D::Error::custom("edits: must be a list like [{\"old\": \"…\", \"new\": \"…\"}]");
    let mut given = Value::deserialize(given)?;
    if let Value::String(text) = &given {
        given = serde_json::from_str(text).map_err(|_| shape())?;
    }
    if given.is_null() {
        return Ok(Vec::new());
    }
    if given.is_object() {
        given = Value::Array(vec![given]);
    }
    serde_json::from_value(given).map_err(|_| shape())
}

/// A text with plain line ends, and the way back to where things really are.
struct Plain {
    text: String,
    /// Where in `text` a line end was two characters.
    pairs: Vec<usize>,
}

impl Plain {
    fn new(original: &str) -> Self {
        let mut text = String::with_capacity(original.len());
        let mut pairs = Vec::new();
        for (index, part) in original.split("\r\n").enumerate() {
            if index > 0 {
                pairs.push(text.len());
                text.push('\n');
            }
            text.push_str(part);
        }
        Self { text, pairs }
    }

    fn original(&self, at: usize) -> usize {
        at + self.pairs.partition_point(|pair| *pair < at)
    }

    /// The line end most lines have.
    fn line_end(&self) -> &'static str {
        let all = self.text.matches('\n').count();
        if self.pairs.len() * 2 > all {
            "\r\n"
        } else {
            "\n"
        }
    }

    fn line_of(&self, at: usize) -> usize {
        self.text[..at].matches('\n').count() + 1
    }
}

pub(super) fn plain(text: &str) -> String {
    text.replace("\r\n", "\n")
}

/// `new` with the line ends that `original` has.
pub(super) fn with_line_ends_of(original: &str, new: &str) -> String {
    plain(new).replace('\n', Plain::new(original).line_end())
}

fn pairs_of(line: &str) -> Vec<(char, char)> {
    let chars: Vec<_> = line
        .chars()
        .filter(|char| !char.is_whitespace())
        .take(300)
        .collect();
    let mut pairs: Vec<_> = chars.windows(2).map(|pair| (pair[0], pair[1])).collect();
    pairs.sort_unstable();
    pairs
}

/// How much two lines have in common, from 0 to 1.
fn alike(a: &[(char, char)], b: &[(char, char)]) -> f64 {
    let (mut at, mut other, mut shared) = (0, 0, 0_usize);
    while at < a.len() && other < b.len() {
        match a[at].cmp(&b[other]) {
            std::cmp::Ordering::Less => at += 1,
            std::cmp::Ordering::Greater => other += 1,
            std::cmp::Ordering::Equal => {
                (at, other, shared) = (at + 1, other + 1, shared + 1);
            }
        }
    }
    (2 * shared) as f64 / (a.len() + b.len()).max(1) as f64
}

/// What in the file looks most like `old`, to copy from.
fn nearest(text: &str, old: &str) -> Option<String> {
    let skipped = old
        .lines()
        .take_while(|line| line.trim().is_empty())
        .count();
    let wanted = pairs_of(old.lines().nth(skipped)?);
    let (score, line) = text
        .lines()
        .take(MAX_COMPARED)
        .enumerate()
        .map(|(index, line)| (alike(&wanted, &pairs_of(line)), index))
        .max_by(|a, b| a.0.total_cmp(&b.0).then(b.1.cmp(&a.1)))?;
    if score < ALIKE {
        return None;
    }
    let count = old.lines().count().min(MAX_SHOWN_LINES);
    let start = line.saturating_sub(skipped);
    let place: Vec<_> = text.lines().skip(start).take(count).collect();
    let place: String = place.join("\n").chars().take(MAX_SHOWN_CHARS).collect();
    Some(format!("line {}:\n{place}", start + 1))
}

fn find(plain: &Plain, old: &str) -> Result<usize, String> {
    if old.is_empty() {
        return Err(
            "`old` is empty. To add text, give a line that is there as `old` and the \
                    same line with the addition as `new`"
                .into(),
        );
    }
    let places: Vec<_> = plain.text.match_indices(old).map(|(at, _)| at).collect();
    match places.as_slice() {
        [only] => Ok(*only),
        [] => {
            let hint = match nearest(&plain.text, old) {
                Some(place) => format!("The file has something like it at {place}"),
                None => "Read the file again".into(),
            };
            Err(format!(
                "`old` is not in the file. It must match exactly, spaces and line breaks \
                 included. {hint}"
            ))
        }
        many => {
            let lines: Vec<_> = many
                .iter()
                .take(5)
                .map(|at| plain.line_of(*at).to_string())
                .collect();
            Err(format!(
                "`old` is in the file {} times (line {}). Add neighbouring lines to it, so that \
                 it fits only one place",
                many.len(),
                lines.join(", ")
            ))
        }
    }
}

/// Every edit is looked up in `original`, not in what earlier ones made of it.
/// Untouched lines keep the line ends they have.
pub(super) fn apply(original: &str, edits: &[Edit]) -> Result<String, String> {
    if edits.is_empty() {
        return Err("edits: give at least one".into());
    }
    let file = Plain::new(original);
    let mut places = Vec::new();
    for (index, edit) in edits.iter().enumerate() {
        let old = plain(&edit.old);
        let at = find(&file, &old).map_err(|why| format!("edits[{index}]: {why}"))?;
        places.push((at, at + old.len(), index));
    }
    places.sort_unstable();
    if let Some(pair) = places.windows(2).find(|pair| pair[0].1 > pair[1].0) {
        return Err(format!(
            "edits[{}] and edits[{}] overlap. Make them one",
            pair[0].2, pair[1].2
        ));
    }
    let mut done = String::with_capacity(original.len());
    let mut copied = 0;
    for (start, end, index) in places {
        done.push_str(&original[copied..file.original(start)]);
        done.push_str(&plain(&edits[index].new).replace('\n', file.line_end()));
        copied = file.original(end);
    }
    done.push_str(&original[copied..]);
    Ok(done)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn edit(old: &str, new: &str) -> Edit {
        Edit {
            old: old.into(),
            new: new.into(),
        }
    }

    #[test]
    fn several_edits_are_matched_against_the_original() {
        let text = "one\r\ntwo\r\nthree\n";
        let done = apply(text, &[edit("three", "3\n4"), edit("one\ntwo", "two\none")]).unwrap();
        assert_eq!(done, "two\r\none\r\n3\r\n4\n");
        assert_eq!(apply("甲\n乙\n", &[edit("甲\n", "")]).unwrap(), "乙\n");
        // Only the lines that are touched change.
        assert_eq!(
            apply("a\nb\r\nc\r\n", &[edit("c", "d")]).unwrap(),
            "a\nb\r\nd\r\n"
        );
    }

    #[test]
    fn what_goes_wrong_says_how_to_go_on() {
        let text = "fn main() {\n    let name = \"Loki\";\n    run(name);\n}\n}\n";
        let fails = |edits: &[Edit]| apply(text, edits).unwrap_err();
        let missing = fails(&[edit("  let name = 'Loki';", "x")]);
        assert!(
            missing.contains("line 2:\n    let name = \"Loki\";"),
            "{missing}"
        );
        let missing = fails(&[edit("something else entirely", "x")]);
        assert!(missing.contains("Read the file again"), "{missing}");
        let several = fails(&[edit("}", "x")]);
        assert!(several.contains("2 times (line 4, 5)"), "{several}");
        let overlap = fails(&[edit("run(name)", "x"), edit("name);", "y")]);
        assert!(
            overlap.contains("edits[0] and edits[1] overlap"),
            "{overlap}"
        );
        assert!(fails(&[edit("", "x")]).contains("is empty"));
        assert!(fails(&[]).contains("at least one"));
    }
}
