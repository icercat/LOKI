//! Shows a change the way [`FileChange`] describes it.

use std::time::Duration;

use loki_protocol::FileChange;
use similar::{ChangeTag, TextDiff};

use crate::tools::signs::spelled_out;

/// Unchanged lines around a change, if there is room for them.
const AROUND: usize = 3;
/// A person has to be able to look through all of it.
const MAX_LINES: usize = 1_000;
const MAX_BYTES: usize = 64 * 1024;
/// After this the difference may be longer than it had to be, but is true.
const LIMIT: Duration = Duration::from_millis(500);

/// The diff with `around` unchanged lines. `None` when it is too long: a yes
/// must never cover something that was not shown.
fn lines(diff: &TextDiff<'_, '_, str>, around: usize) -> Option<Vec<String>> {
    let (mut shown, mut bytes) = (Vec::new(), 0);
    for (index, group) in diff.grouped_ops(around).iter().enumerate() {
        let changes = group.iter().flat_map(|part| diff.iter_changes(part));
        let lines = changes.map(|change| {
            let sign = match change.tag() {
                ChangeTag::Insert => '+',
                ChangeTag::Delete => '-',
                ChangeTag::Equal => ' ',
            };
            let line = change.value();
            format!(
                "{sign}{}",
                spelled_out(line.strip_suffix('\n').unwrap_or(line))
            )
        });
        let parting = (index > 0).then(|| "@".to_owned());
        for line in parting.into_iter().chain(lines) {
            bytes += line.len() + 1;
            if shown.len() == MAX_LINES || bytes > MAX_BYTES {
                return None;
            }
            shown.push(line);
        }
    }
    Some(shown)
}

/// `old` and `new` have plain line ends.
pub(super) fn change(path: String, old: Option<&str>, new: &str) -> Result<FileChange, String> {
    let old_text = old.unwrap_or_default();
    let diff = TextDiff::configure()
        .timeout(LIMIT)
        .diff_lines(old_text, new);
    let shown = lines(&diff, AROUND)
        .or_else(|| lines(&diff, 0))
        .ok_or_else(|| {
            format!(
                "this is too much for the user to look through at once: {MAX_LINES} lines and {} \
                 KB at most. Go in smaller steps: write the first part of a new file, then add \
                 the rest with edit_file, one call after another",
                MAX_BYTES >> 10
            )
        })?;
    let count = |sign: char| shown.iter().filter(|line| line.starts_with(sign)).count() as u32;
    Ok(FileChange {
        path,
        is_new: old.is_none(),
        added: count('+'),
        removed: count('-'),
        diff: shown.join("\n"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distant_places_are_parted_and_everything_is_counted() {
        let old: Vec<_> = (1..=30).map(|n| format!("line {n}")).collect();
        let mut new = old.clone();
        new[1] = "second".into();
        new.remove(27);
        let change = change("a".into(), Some(&old.join("\n")), &new.join("\n")).unwrap();
        assert_eq!(
            change.diff,
            " line 1\n-line 2\n+second\n line 3\n line 4\n line 5\n@\n line 25\n line 26\n \
             line 27\n-line 28\n line 29\n line 30"
        );
        assert_eq!((change.added, change.removed, change.is_new), (1, 2, false));
    }

    #[test]
    fn everything_is_shown_or_nothing() {
        let of = |new: &str| change("a".into(), None, new);
        let whole = of(&"x\n".repeat(MAX_LINES)).unwrap();
        assert_eq!(whole.diff.lines().count(), MAX_LINES);
        assert!(of(&"x\n".repeat(MAX_LINES + 1)).is_err());
        assert!(of(&"x".repeat(MAX_BYTES)).is_err());
        assert!(of(&"x".repeat(MAX_BYTES - 2)).is_ok());
        // What is hidden takes room too once it is spelled out.
        assert!(of(&"\u{200b}".repeat(MAX_BYTES / 4)).is_err());
    }
}
