//! Shows a change the way [`FileChange`] describes it.

use std::time::Duration;

use loki_protocol::FileChange;
use similar::{ChangeTag, TextDiff};

/// Unchanged lines around a change.
const AROUND: usize = 3;
const MAX_LINES: usize = 400;
const MAX_BYTES: usize = 20 * 1024;
const MAX_LINE_CHARS: usize = 500;
/// After this the difference may be longer than it had to be, but is true.
const LIMIT: Duration = Duration::from_millis(500);

fn clip(line: &str) -> String {
    let line = line.trim_end_matches(['\n', '\r']);
    let clipped: String = line.chars().take(MAX_LINE_CHARS).collect();
    match clipped.len() < line.len() {
        true => clipped + "…",
        false => clipped,
    }
}

/// `old` and `new` have plain line ends.
pub(super) fn change(path: String, old: Option<&str>, new: &str) -> FileChange {
    let old_text = old.unwrap_or_default();
    let diff = TextDiff::configure()
        .timeout(LIMIT)
        .diff_lines(old_text, new);
    let (mut added, mut removed, mut hidden) = (0, 0, 0);
    let (mut shown, mut bytes) = (Vec::new(), 0);
    for (index, group) in diff.grouped_ops(AROUND).iter().enumerate() {
        let changes = group.iter().flat_map(|part| diff.iter_changes(part));
        let lines = changes.map(|change| {
            let sign = match change.tag() {
                ChangeTag::Insert => '+',
                ChangeTag::Delete => '-',
                ChangeTag::Equal => ' ',
            };
            (sign, format!("{sign}{}", clip(change.value())))
        });
        let parting = (index > 0).then(|| ('@', "@".to_owned()));
        for (sign, line) in parting.into_iter().chain(lines) {
            added += u32::from(sign == '+');
            removed += u32::from(sign == '-');
            bytes += line.len() + 1;
            if shown.len() < MAX_LINES && bytes <= MAX_BYTES {
                shown.push(line);
            } else {
                hidden += 1;
            }
        }
    }
    if hidden > 0 {
        shown.push("@".into());
        shown.push(format!(" （還有 {hidden} 行沒有列出）"));
    }
    FileChange {
        path,
        is_new: old.is_none(),
        diff: shown.join("\n"),
        added,
        removed,
    }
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
        let change = change("a".into(), Some(&old.join("\n")), &new.join("\n"));
        assert_eq!(
            change.diff,
            " line 1\n-line 2\n+second\n line 3\n line 4\n line 5\n@\n line 25\n line 26\n \
             line 27\n-line 28\n line 29\n line 30"
        );
        assert_eq!((change.added, change.removed, change.is_new), (1, 2, false));
    }

    #[test]
    fn a_long_change_is_cut_but_counted_whole() {
        let new = "x".repeat(40) + "\n";
        let change = change("a".into(), None, &new.repeat(3_000));
        assert!(change.is_new && change.diff.len() <= MAX_BYTES + 100);
        assert_eq!((change.added, change.removed), (3_000, 0));
        assert!(change.diff.lines().count() <= MAX_LINES + 2);
        assert!(
            change.diff.ends_with("（還有 2600 行沒有列出）"),
            "{}",
            change.diff
        );
        assert!(
            change
                .diff
                .lines()
                .all(|line| line.starts_with(['+', '-', ' ', '@']))
        );
    }
}
