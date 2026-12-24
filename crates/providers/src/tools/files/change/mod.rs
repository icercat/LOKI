//! Changes files, each only as it was shown to the user.

mod diff;
mod edits;
mod keep;
mod rewrite;
mod runs;

use std::{
    fs::{self, Metadata, OpenOptions},
    io,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
};

use async_trait::async_trait;
use loki_core::slots::{Change, Permission, Tool, ToolError, ToolOutput, ToolSpec};
use loki_protocol::FileChange;
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use self::edits::Edit;
use super::{
    failed,
    folders::{Places, Target},
    off_thread,
    read::load,
    text::Text,
    written_path,
};

const MAX_BYTES: u64 = 2 * 1024 * 1024;
/// Stands for the content of a file that is not there.
const ABSENT: &str = "absent";
const SEAL: &str = "seal";

pub(super) struct Writer {
    places: Arc<Places>,
    before: PathBuf,
    /// Held from the last look at a file until it is written.
    turn: Mutex<()>,
}

pub(super) struct WriteFile(pub Arc<Writer>);
pub(super) struct EditFile(pub Arc<Writer>);

#[derive(Deserialize)]
struct Whole {
    #[serde(deserialize_with = "written_path")]
    path: PathBuf,
    content: String,
    #[serde(default)]
    seal: Option<String>,
}

#[derive(Deserialize)]
struct Pieces {
    #[serde(deserialize_with = "written_path")]
    path: PathBuf,
    #[serde(default, deserialize_with = "edits::edits")]
    edits: Vec<Edit>,
    /// Some models put a single edit beside the path.
    #[serde(flatten)]
    single: Option<Edit>,
    #[serde(default)]
    seal: Option<String>,
}

enum Wish {
    Whole(String),
    Edits(Vec<Edit>),
}

/// The file as it is now.
struct Found {
    bytes: Vec<u8>,
    about: Metadata,
    text: Text,
}

/// Everything about a change except making it.
struct Draft {
    target: Target,
    found: Option<Found>,
    new: Vec<u8>,
    shown: FileChange,
    /// Whether it may be a yes for a while that lets it through.
    may_last: bool,
    seal: String,
}

fn seal_of(bytes: Option<&[u8]>) -> String {
    bytes.map_or_else(
        || ABSENT.to_owned(),
        |bytes| hex::encode(Sha256::digest(bytes)),
    )
}

#[cfg(unix)]
fn is_program(about: &Metadata) -> bool {
    std::os::unix::fs::PermissionsExt::mode(&about.permissions()) & 0o111 != 0
}
/// Windows goes by the name alone.
#[cfg(not(unix))]
fn is_program(_: &Metadata) -> bool {
    false
}

fn find(target: &Target) -> Result<Option<Found>, ToolError> {
    if target.is_new() {
        return Ok(None);
    }
    let about = target.path.metadata().map_err(|error| failed(&error))?;
    if about.permissions().readonly() {
        return Err(ToolError("this file is read-only".into()));
    }
    let (_, bytes) = load(&target.path, MAX_BYTES)?;
    let text = Text::read(&bytes)
        .filter(|_| !super::documents::is_document(&bytes))
        .ok_or_else(|| ToolError("only text files can be changed, and this is none".into()))?;
    Ok(Some(Found { bytes, about, text }))
}

fn made(wish: Wish, found: Option<&Found>) -> Result<String, String> {
    match (wish, found) {
        (Wish::Whole(content), None) => Ok(content),
        // An empty file has no line ends to keep.
        (Wish::Whole(content), Some(found)) if found.text.body.is_empty() => Ok(content),
        (Wish::Whole(content), Some(found)) => {
            // The file keeps its own mark at the start.
            let content = content.trim_start_matches('\u{feff}');
            Ok(edits::with_line_ends_of(&found.text.body, content))
        }
        (Wish::Edits(_), None) => Err("there is no such file. Use write_file to create it".into()),
        (Wish::Edits(edits), Some(found)) => edits::apply(&found.text.body, &edits),
    }
}

impl Writer {
    pub fn new(places: Arc<Places>, data_dir: &Path) -> Self {
        Self {
            places,
            before: data_dir.join(keep::FOLDER),
            turn: Mutex::default(),
        }
    }

    fn draft(&self, path: &Path, wish: Wish) -> Result<Draft, ToolError> {
        let target = self.places.writable(path)?;
        let found = find(&target)?;
        let body = made(wish, found.as_ref()).map_err(ToolError)?;
        if body.contains('\0') {
            return Err(ToolError("only text can be written".into()));
        }
        let old = found.as_ref().map(|found| found.text.body.as_str());
        if old == Some(body.as_str()) {
            return Err(ToolError(
                "this would change nothing; the file is like that already".into(),
            ));
        }
        let new = match &found {
            Some(found) => found.text.bytes(&body).map_err(ToolError)?,
            None => body.clone().into_bytes(),
        };
        if new.len() as u64 > MAX_BYTES {
            return Err(ToolError(format!(
                "a file may have {} MB at most",
                MAX_BYTES >> 20
            )));
        }
        let may_last = !runs::by_itself(&target.path, old.unwrap_or_default(), &body)
            && !found.as_ref().is_some_and(|found| is_program(&found.about));
        let old = old.map(edits::plain);
        let path = target.path.display().to_string();
        let shown = diff::change(path, old.as_deref(), &edits::plain(&body)).map_err(ToolError)?;
        if old.is_some() && (shown.added, shown.removed) == (0, 0) {
            return Err(ToolError(
                "this would only change line ends, which nobody could see".into(),
            ));
        }
        Ok(Draft {
            shown,
            may_last,
            seal: seal_of(found.as_ref().map(|found| found.bytes.as_slice())),
            target,
            found,
            new,
        })
    }

    /// What the user decides about, and the arguments that stand for just that.
    fn permission(
        &self,
        path: &Path,
        wish: Wish,
        mut arguments: Value,
    ) -> Result<Permission, ToolError> {
        // A bare list of values would be understood, but has no room for a seal.
        if !arguments.is_object() {
            return Err(ToolError("the arguments must be an object".into()));
        }
        let draft = self.draft(path, wish)?;
        arguments["path"] = draft.shown.path.as_str().into();
        arguments[SEAL] = draft.seal.into();
        Ok(Permission::Change(Change {
            shown: draft.shown,
            may_last: draft.may_last,
            arguments,
        }))
    }

    fn apply(&self, path: &Path, wish: Wish, seal: Option<&str>) -> Result<String, ToolError> {
        let _turn = self.turn.lock().unwrap_or_else(PoisonError::into_inner);
        let stale = || {
            ToolError(
                "the file is not the one the user saw any more. Read it again, then ask again"
                    .into(),
            )
        };
        let is_same = |seal_now: &str| seal == Some(seal_now);
        // Asked first, because an edit that no longer fits would say something
        // less helpful.
        let target = self.places.writable(path)?;
        let now = match target.is_new() {
            true => None,
            false => Some(load(&target.path, MAX_BYTES).map_err(|_| stale())?.1),
        };
        if target.path != path || !is_same(&seal_of(now.as_deref())) {
            return Err(stale());
        }
        let draft = self.draft(path, wish)?;
        if !is_same(&draft.seal) {
            return Err(stale());
        }
        match &draft.found {
            Some(found) => {
                keep::keep(&self.before, &draft.target.path, &found.bytes, &found.about).map_err(
                    |error| {
                        ToolError(format!(
                            "nothing was changed: no copy could be kept: {error}"
                        ))
                    },
                )?;
                rewrite::rewrite(&draft.target.path, &found.bytes, &draft.new)
            }
            None => self
                .create(&draft)
                .map_err(|error| format!("nothing was changed: {error}")),
        }
        .map_err(ToolError)?;
        Ok(summary(&draft.shown))
    }

    /// Never writes over a file that came up in the meantime.
    fn create(&self, draft: &Draft) -> io::Result<()> {
        let path = &draft.target.path;
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder)?;
            // Someone may have put a link in the way.
            if dunce::canonicalize(folder)? != folder {
                return Err(io::Error::other("its folder leads somewhere else"));
            }
        }
        let file = OpenOptions::new().write(true).create_new(true).open(path)?;
        keep::fill(file, &draft.new).inspect_err(|_| forget(path))
    }
}

/// All the model hears of a change it wrote itself.
fn summary(done: &FileChange) -> String {
    let FileChange {
        path,
        added,
        removed,
        ..
    } = done;
    let verb = if done.is_new { "Created" } else { "Changed" };
    format!("{verb} {path}: +{added} -{removed}")
}

fn forget(path: &Path) {
    if let Err(error) = fs::remove_file(path) {
        tracing::warn!(%error, "an unfinished file stays");
    }
}

impl Pieces {
    fn all(self) -> Vec<Edit> {
        self.edits.into_iter().chain(self.single).collect()
    }
}

#[async_trait]
impl Tool for WriteFile {
    fn spec(&self) -> Option<ToolSpec> {
        if self.0.places.folders.all().is_empty() {
            return None;
        }
        super::super::spec(
            "write_file",
            "Writes a whole text file in an open folder, new or not, up to 1000 lines. The user \
             sees the change first and decides. To change a part, use edit_file.",
            &[
                ("path", "The full path."),
                ("content", "All of the file's text."),
            ],
        )
    }

    fn permission(&self, arguments: &Value) -> Result<Permission, ToolError> {
        let Whole { path, content, .. } = super::super::parse(arguments.clone())?;
        self.0
            .permission(&path, Wish::Whole(content), arguments.clone())
    }

    async fn call(&self, arguments: Value) -> Result<ToolOutput, ToolError> {
        let Whole {
            path,
            content,
            seal,
        } = super::super::parse(arguments)?;
        let writer = Arc::clone(&self.0);
        off_thread(move || writer.apply(&path, Wish::Whole(content), seal.as_deref()))
            .await
            .map(ToolOutput::from)
    }
}

#[async_trait]
impl Tool for EditFile {
    fn spec(&self) -> Option<ToolSpec> {
        if self.0.places.folders.all().is_empty() {
            return None;
        }
        Some(ToolSpec {
            name: "edit_file".into(),
            description: "Replaces text in a text file, after the user has seen the change and \
                          agreed. Read the file first. Put all changes to one file in one call."
                .into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "path": { "type": "string", "description": "The full path." },
                    "edits": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "properties": {
                                "old": {
                                    "type": "string",
                                    "description": "Copied exactly from the file. As short as \
                                        can be, but found only once.",
                                },
                                "new": { "type": "string", "description": "What takes its place." },
                            },
                            "required": ["old", "new"],
                        },
                    },
                },
                "required": ["path", "edits"],
            }),
        })
    }

    fn permission(&self, arguments: &Value) -> Result<Permission, ToolError> {
        let pieces: Pieces = super::super::parse(arguments.clone())?;
        let path = pieces.path.clone();
        self.0
            .permission(&path, Wish::Edits(pieces.all()), arguments.clone())
    }

    async fn call(&self, arguments: Value) -> Result<ToolOutput, ToolError> {
        let mut pieces: Pieces = super::super::parse(arguments)?;
        let (path, seal) = (pieces.path.clone(), pieces.seal.take());
        let writer = Arc::clone(&self.0);
        off_thread(move || writer.apply(&path, Wish::Edits(pieces.all()), seal.as_deref()))
            .await
            .map(ToolOutput::from)
    }
}
