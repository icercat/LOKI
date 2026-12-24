//! Finds files by name and by what is in them.

use std::{
    collections::VecDeque,
    fs,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

use async_trait::async_trait;
use loki_core::slots::{Tool, ToolError, ToolOutput, ToolSpec};
use serde::{Deserialize, Deserializer};
use serde_json::{Value, json};

use super::{
    folders::{Places, is_elsewhere, is_hidden},
    off_thread,
    read::load,
    text::Text,
};
use crate::tools::PIECE_CHARS;

const LIMIT: Duration = Duration::from_secs(10);
const MAX_VISITED: usize = 100_000;
const MAX_FOUND: usize = 60;
const MAX_PER_FILE: usize = 5;
const MAX_FILE_BYTES: u64 = 4 * 1024 * 1024;
const MAX_LINE_CHARS: usize = 200;
const NOTE_CHARS: usize = 120;
/// Full of files that no person wrote.
const HEAVY: [&str; 6] = [
    "node_modules",
    "target",
    "__pycache__",
    "venv",
    "$recycle.bin",
    "system volume information",
];

pub(super) struct SearchFiles(pub Arc<Places>);

#[derive(Deserialize)]
struct Asked {
    #[serde(default, deserialize_with = "maybe_path")]
    folder: Option<PathBuf>,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    text: Option<String>,
}

fn maybe_path<'de, D: Deserializer<'de>>(given: D) -> Result<Option<PathBuf>, D::Error> {
    #[derive(Deserialize)]
    struct Written(#[serde(deserialize_with = "super::written_path")] PathBuf);
    let written = Option::<Written>::deserialize(given)?;
    Ok(written
        .map(|Written(path)| path)
        .filter(|path| !path.as_os_str().is_empty()))
}

/// `*` stands for anything and `?` for one character.
fn fits(pattern: &[char], name: &[char]) -> bool {
    let (mut at, mut name_at) = (0, 0);
    // Where the last star was, and how much of the name it covers.
    let mut star: Option<(usize, usize)> = None;
    while name_at < name.len() {
        match pattern.get(at) {
            Some('*') => {
                star = Some((at, name_at));
                at += 1;
            }
            Some(char) if *char == '?' || *char == name[name_at] => {
                at += 1;
                name_at += 1;
            }
            _ => {
                let Some((star_at, covered)) = star else {
                    return false;
                };
                star = Some((star_at, covered + 1));
                at = star_at + 1;
                name_at = covered + 1;
            }
        }
    }
    pattern[at..].iter().all(|char| *char == '*')
}

/// Part of a name, or a pattern such as `*.md` or `src/**/*.rs`.
struct Name {
    pattern: Vec<char>,
    is_path: bool,
}

impl Name {
    fn new(asked: &str) -> Self {
        let asked = asked.to_lowercase().replace('\\', "/").replace("**/", "*");
        let is_pattern = asked.contains(['*', '?']);
        let pattern = match is_pattern {
            true => asked.trim_start_matches("./").to_owned(),
            false => format!("*{asked}*"),
        };
        Self {
            is_path: pattern.contains('/'),
            pattern: pattern.chars().collect(),
        }
    }

    /// `inside` is the way from the folder that is searched.
    fn is(&self, name: &str, inside: &Path) -> bool {
        let chars = |text: &str| text.to_lowercase().chars().collect::<Vec<_>>();
        if self.is_path {
            let inside = inside.to_string_lossy().replace('\\', "/");
            return fits(&self.pattern, &chars(&inside));
        }
        fits(&self.pattern, &chars(name))
    }
}

struct Search {
    name: Option<Name>,
    /// In lower case.
    text: Option<String>,
    begun: Instant,
    visited: usize,
    found: Vec<String>,
    chars: usize,
    /// Why it ended early.
    stopped: Option<&'static str>,
}

/// The line, cut to what surrounds the match.
fn clip(line: &str, wanted: &str) -> String {
    let line = line.trim();
    let count = line.chars().count();
    if count <= MAX_LINE_CHARS {
        return line.to_owned();
    }
    let lower = line.to_lowercase();
    let before = lower
        .find(wanted)
        .map_or(0, |at| lower[..at].chars().count());
    let start = before
        .saturating_sub(MAX_LINE_CHARS / 3)
        .min(count - MAX_LINE_CHARS);
    let part: String = line.chars().skip(start).take(MAX_LINE_CHARS).collect();
    format!("…{part}…")
}

impl Search {
    fn is_over(&mut self) -> bool {
        if self.stopped.is_none() {
            self.stopped = if self.found.len() >= MAX_FOUND || self.chars > PIECE_CHARS - NOTE_CHARS
            {
                Some("there may be more")
            } else if self.visited > MAX_VISITED || self.begun.elapsed() > LIMIT {
                Some("it took too long, so not everything was searched")
            } else {
                None
            };
        }
        self.stopped.is_some()
    }

    fn add(&mut self, line: String) {
        self.chars += line.chars().count() + 1;
        self.found.push(line);
    }

    fn look_inside(&mut self, path: &Path, wanted: &str, places: &Places) {
        // What cannot be read has nothing to show.
        let Some(text) = load(path, MAX_FILE_BYTES)
            .ok()
            .and_then(|(_, bytes)| Text::read(&bytes))
        else {
            return;
        };
        let lines = text.body.lines().enumerate();
        let mut matching = lines
            .filter(|(_, line)| line.to_lowercase().contains(wanted))
            .peekable();
        if matching.peek().is_none() || places.is_linked_to_own(path) {
            return;
        }
        for (number, line) in matching.take(MAX_PER_FILE) {
            let shown = clip(line, wanted);
            self.add(format!("{}:{}: {shown}", path.display(), number + 1));
        }
    }

    fn visit(&mut self, path: &Path, name: &str, inside: &Path, places: &Places) {
        if self
            .name
            .as_ref()
            .is_some_and(|wanted| !wanted.is(name, inside))
        {
            return;
        }
        match self.text.clone() {
            Some(wanted) => self.look_inside(path, &wanted, places),
            None => self.add(path.display().to_string()),
        }
    }

    /// Nearby folders first. Links are not followed, wherever they lead.
    fn walk(&mut self, root: &Path, places: &Places) {
        let mut waiting = VecDeque::from([root.to_owned()]);
        while let Some(folder) = waiting.pop_front() {
            let mut entries: Vec<_> = fs::read_dir(&folder)
                .into_iter()
                .flatten()
                .flatten()
                .collect();
            entries.sort_by_key(fs::DirEntry::file_name);
            for entry in entries {
                self.visited += 1;
                if self.is_over() {
                    return;
                }
                let (path, name) = (entry.path(), entry.file_name());
                let name = name.to_string_lossy();
                let Ok(about) = entry.metadata() else {
                    continue;
                };
                if about.is_symlink() || is_hidden(&name, Some(&about)) || !places.is_open(&path) {
                    continue;
                }
                if about.is_dir() {
                    if !HEAVY.contains(&name.to_lowercase().as_str()) {
                        waiting.push_back(path);
                    }
                } else if about.is_file() && (self.text.is_none() || !is_elsewhere(&about)) {
                    let inside = path.strip_prefix(root).unwrap_or(&path);
                    self.visit(&path, &name, inside, places);
                }
            }
        }
    }

    fn report(mut self) -> String {
        let note = self
            .stopped
            .map(|why| format!("[{why}. Name a folder, or ask for less]"));
        // The last file may have gone past the end.
        while self.chars > PIECE_CHARS - NOTE_CHARS {
            let last = self.found.pop().unwrap_or_default();
            self.chars -= last.chars().count() + 1;
        }
        let found = match self.found.is_empty() {
            true => "nothing found".to_owned(),
            false => self.found.join("\n"),
        };
        [Some(found), note]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join("\n")
    }
}

/// Open folders without those that lie in another one.
fn outermost(folders: &[PathBuf]) -> Vec<PathBuf> {
    let is_inside = |folder: &PathBuf| {
        let mut others = folders.iter().filter(|other| *other != folder);
        others.any(|other| folder.starts_with(other))
    };
    folders
        .iter()
        .filter(|folder| !is_inside(folder))
        .cloned()
        .collect()
}

fn search(asked: Asked, places: &Places) -> Result<String, ToolError> {
    let given = |text: Option<String>| {
        text.map(|text| text.trim().to_owned())
            .filter(|text| !text.is_empty())
    };
    let (name, text) = (given(asked.name), given(asked.text));
    if name.is_none() && text.is_none() {
        return Err(ToolError("name or text: say what to look for".into()));
    }
    let roots = match asked.folder {
        Some(folder) => vec![places.resolve(&folder)?],
        None => outermost(places.folders.all()),
    };
    if roots.iter().any(|root| !root.is_dir()) {
        return Err(ToolError("folder: this is not a folder".into()));
    }
    let mut search = Search {
        name: name.map(|name| Name::new(&name)),
        text: text.map(|text| text.to_lowercase()),
        begun: Instant::now(),
        visited: 0,
        found: Vec::new(),
        chars: 0,
        stopped: None,
    };
    roots.iter().for_each(|root| search.walk(root, places));
    Ok(search.report())
}

#[async_trait]
impl Tool for SearchFiles {
    fn spec(&self) -> Option<ToolSpec> {
        if self.0.folders.all().is_empty() {
            return None;
        }
        Some(ToolSpec {
            name: "search_files".into(),
            description: "Finds files in the open folders by name, by a text in them, or both. \
                          The text inside PDF and Office files is not searched."
                .into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "name": { "type": "string", "description": "Part of the name, or a pattern such as *.md." },
                    "text": { "type": "string", "description": "Exact words on one line." },
                    "folder": { "type": "string", "description": "The full path. All open folders when left out." },
                },
            }),
        })
    }

    async fn call(&self, arguments: Value) -> Result<ToolOutput, ToolError> {
        let asked: Asked = super::super::parse(arguments)?;
        let places = Arc::clone(&self.0);
        off_thread(move || search(asked, &places))
            .await
            .map(ToolOutput::from)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_found_by_part_and_by_pattern() {
        let is = |pattern: &str, path: &str| {
            let path = Path::new(path);
            Name::new(pattern).is(&path.file_name().unwrap().to_string_lossy(), path)
        };
        for (pattern, path) in [
            ("report", "2026/Report final.docx"),
            ("報告", "年度報告.pdf"),
            ("*.md", "docs/README.MD"),
            ("a?c.txt", "abc.txt"),
            ("**/*.rs", "src/deep/main.rs"),
            ("**/*.rs", "main.rs"),
            ("src/**/*.rs", "src/deep/er/main.rs"),
            ("src/*.rs", "src/main.rs"),
            ("*", "anything"),
        ] {
            assert!(is(pattern, path), "{pattern} {path}");
        }
        for (pattern, path) in [
            ("*.md", "README.md.txt"),
            ("a?c.txt", "ac.txt"),
            ("src/*.rs", "lib/main.rs"),
            ("report", "Report/other.txt"),
        ] {
            assert!(!is(pattern, path), "{pattern} {path}");
        }
    }

    #[test]
    fn a_long_line_is_cut_around_the_match() {
        let line = format!("{}Needle{}", "長".repeat(500), "尾".repeat(500));
        let clipped = clip(&line, "needle");
        assert!(clipped.contains("Needle"));
        assert!(clipped.chars().count() <= MAX_LINE_CHARS + 2);
    }
}
