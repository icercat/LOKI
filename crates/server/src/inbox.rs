//! Files that users hand over, a folder per conversation.

use std::{
    fs::{self, OpenOptions},
    io::{self, Write},
    path::{Component, Path, PathBuf},
};

use base64::{Engine as _, engine::general_purpose::STANDARD};
use loki_core::{EngineError, StoreError, store::Store};
use loki_protocol::ServerMessage;
use loki_providers::{GONE, is_deceiving};
use tokio::sync::Mutex;

use crate::{
    host::HostState,
    socket::{describe, error},
};

const INBOX: &str = "inbox";

const MAX_PART_BYTES: usize = 1024 * 1024;
const MAX_FILE_BYTES: u64 = 20 * 1024 * 1024;
const MAX_FILES: usize = 100;
const MAX_CONVERSATION_BYTES: u64 = 200 * 1024 * 1024;
/// All conversations together, so that no device can fill the disk.
const MAX_INBOX_BYTES: u64 = 2 * 1024 * 1024 * 1024;
/// Leaves room for a number after it, and for the way to it on Windows.
const MAX_NAME_CHARS: usize = 80;
const MAX_NAME_BYTES: usize = 200;
const MAX_ENDING_CHARS: usize = 12;
const NAMELESS: &str = "file";

pub(crate) struct Inbox {
    folder: PathBuf,
    /// Held while files come or go, so that none can be added to a
    /// conversation that is being deleted.
    turn: Mutex<()>,
    most_bytes: u64,
}

#[derive(Debug)]
enum Refusal {
    Foreign,
    TooLarge,
    TooMany,
    Full,
    Io(io::Error),
}

impl From<io::Error> for Refusal {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

impl Refusal {
    fn answer(self) -> ServerMessage {
        match self {
            Self::Foreign => error("bad_message", "this file is not one of this conversation"),
            Self::TooLarge => error("too_large", "a file may have 20 MB at most"),
            Self::TooMany => error("too_many", "this conversation has too many files"),
            Self::Full => error(
                "inbox_full",
                "all conversations together have too many files",
            ),
            Self::Io(problem) => {
                tracing::error!(%problem, "could not keep a file");
                error("internal", "the host could not save the file")
            }
        }
    }
}

/// Whether Windows takes the name for a device, whatever its ending.
fn is_device(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or_default().trim();
    let stem = stem.to_uppercase();
    let mut chars = stem.chars();
    let last = chars.next_back();
    let is_port = matches!(chars.as_str(), "COM" | "LPT")
        && last.is_some_and(|last| "0123456789¹²³".contains(last));
    is_port || ["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"].contains(&stem.as_str())
}

/// The start of `text` that fits, both in characters and in bytes.
fn fit(text: &str, chars: usize, bytes: usize) -> &str {
    let ends = text.char_indices().map(|(at, char)| at + char.len_utf8());
    let end = ends.take(chars).take_while(|end| *end <= bytes).last();
    &text[..end.unwrap_or(0)]
}

/// The name in two parts, as it can be used on every system.
fn clean(name: &str) -> (String, String) {
    let name = name.rsplit(['/', '\\']).next().unwrap_or_default();
    let name: String = name
        .chars()
        .filter(|char| !char.is_control() && !is_deceiving(*char))
        .map(|char| if "<>:\"|?*".contains(char) { '_' } else { char })
        .collect();
    let name = name
        .trim_start_matches(['.', ' '])
        .trim_end_matches(['.', ' ']);
    let (stem, ending) = match name.rfind('.') {
        Some(at) if name[at..].chars().count() <= MAX_ENDING_CHARS => name.split_at(at),
        _ => (name, ""),
    };
    let stem = fit(stem, MAX_NAME_CHARS, MAX_NAME_BYTES).trim_end_matches(['.', ' ']);
    let stem = match stem {
        "" => NAMELESS.to_owned(),
        stem if is_device(stem) => format!("_{stem}"),
        stem => stem.to_owned(),
    };
    (stem, ending.to_owned())
}

/// Size and number of the files that are there already.
fn taken(folder: &Path) -> io::Result<(u64, usize)> {
    let mut taken = (0, 0);
    for entry in fs::read_dir(folder)? {
        taken = (taken.0 + entry?.metadata()?.len(), taken.1 + 1);
    }
    Ok(taken)
}

/// Size of everything that was ever handed over and is still there.
fn taken_by_all(inbox: &Path) -> io::Result<u64> {
    let mut bytes = 0;
    for entry in fs::read_dir(inbox)? {
        let entry = entry?;
        if entry.file_type()?.is_dir() {
            bytes += taken(&entry.path())?.0;
        }
    }
    Ok(bytes)
}

/// A new file under this name or the next free one like it.
fn create(folder: &Path, name: &str) -> io::Result<(PathBuf, fs::File)> {
    let (stem, ending) = clean(name);
    for number in 1..=MAX_FILES + 1 {
        let name = match number {
            1 => format!("{stem}{ending}"),
            _ => format!("{stem} ({number}){ending}"),
        };
        let path = folder.join(name);
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(file) => return Ok((path, file)),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
    }
    Err(io::ErrorKind::AlreadyExists.into())
}

/// A file that an earlier part went to, opened to go on with it.
fn reopen(folder: &Path, path: &Path) -> Result<(PathBuf, fs::File), Refusal> {
    let inside = path.strip_prefix(folder).map_err(|_| Refusal::Foreign)?;
    let mut parts = inside.components();
    let (Some(Component::Normal(name)), None) = (parts.next(), parts.next()) else {
        return Err(Refusal::Foreign);
    };
    // Windows would open another content of the file with this.
    if name.to_string_lossy().contains(':') {
        return Err(Refusal::Foreign);
    }
    let path = folder.join(name);
    let is_file = path.symlink_metadata().is_ok_and(|about| about.is_file());
    if !is_file {
        return Err(Refusal::Foreign);
    }
    let file = OpenOptions::new().append(true).open(&path)?;
    Ok((path, file))
}

fn save(folder: &Path, name: &str, path: Option<&Path>, data: &[u8]) -> Result<PathBuf, Refusal> {
    fs::create_dir_all(folder)?;
    if !folder.symlink_metadata()?.is_dir() {
        return Err(Refusal::Foreign);
    }
    let (bytes, files) = taken(folder)?;
    if files >= MAX_FILES + usize::from(path.is_some())
        || bytes + data.len() as u64 > MAX_CONVERSATION_BYTES
    {
        return Err(Refusal::TooMany);
    }
    let (path, mut file) = match path {
        Some(path) => reopen(folder, path)?,
        None => create(folder, name)?,
    };
    let written = match file.metadata()?.len() + data.len() as u64 {
        whole if whole > MAX_FILE_BYTES => Err(Refusal::TooLarge),
        _ => file.write_all(data).map_err(Refusal::from),
    };
    drop(file);
    // Half a file is of no use to anybody.
    written.inspect_err(|_| {
        if let Err(error) = fs::remove_file(&path) {
            tracing::warn!(%error, "an unfinished file stays");
        }
    })?;
    Ok(path)
}

/// One part of a file, as `file.add` brings it.
pub(crate) struct Part {
    pub conversation_id: String,
    pub name: String,
    pub data: String,
    pub path: Option<String>,
}

impl Inbox {
    /// `data_dir` has to exist.
    pub fn new(data_dir: &Path) -> io::Result<Self> {
        Ok(Self {
            folder: std::path::absolute(data_dir)?.join(INBOX),
            turn: Mutex::default(),
            most_bytes: MAX_INBOX_BYTES,
        })
    }

    pub fn folder(&self) -> &Path {
        &self.folder
    }

    /// `None` for an id that is no plain name.
    fn folder_of(&self, conversation_id: &str) -> Option<PathBuf> {
        let is_plain = |char: char| char.is_ascii_alphanumeric() || char == '-';
        let is_id = !conversation_id.is_empty() && conversation_id.chars().all(is_plain);
        is_id.then(|| self.folder.join(conversation_id))
    }

    fn mark_of(&self, conversation_id: &str) -> PathBuf {
        self.folder.join(format!("{conversation_id}{GONE}"))
    }

    async fn add(&self, store: &dyn Store, part: Part) -> ServerMessage {
        // A little more, because Base64 may end with room.
        if part.data.len() > MAX_PART_BYTES.div_ceil(3) * 4 {
            return error("too_large", "a part may have 1 MB at most");
        }
        let Ok(data) = STANDARD.decode(&part.data) else {
            return error("bad_message", "not a file");
        };
        let Some(folder) = self.folder_of(&part.conversation_id) else {
            return describe(&StoreError::NotFound.into());
        };
        let _turn = self.turn.lock().await;
        if let Err(problem) = store.conversation(&part.conversation_id).await {
            return describe(&problem.into());
        }
        let (inbox, most_bytes) = (self.folder.clone(), self.most_bytes);
        let saving = tokio::task::spawn_blocking(move || {
            fs::create_dir_all(&inbox)?;
            if taken_by_all(&inbox)? + data.len() as u64 > most_bytes {
                return Err(Refusal::Full);
            }
            save(
                &folder,
                &part.name,
                part.path.as_deref().map(Path::new),
                &data,
            )
        });
        match saving.await {
            Ok(Ok(path)) => ServerMessage::FileAdded {
                path: path.display().to_string(),
            },
            Ok(Err(refusal)) => refusal.answer(),
            Err(problem) => Refusal::Io(io::Error::other(problem)).answer(),
        }
    }

    /// Runs `delete` and takes the files with it. A mark is left as long as
    /// they are there, because Windows keeps a file that someone has open.
    async fn delete_with(
        &self,
        conversation_id: &str,
        delete: impl Future<Output = Result<(), EngineError>>,
    ) -> Result<(), EngineError> {
        let _turn = self.turn.lock().await;
        let folder = self.folder_of(conversation_id);
        let Some(folder) = folder.filter(|folder| folder.exists()) else {
            return delete.await;
        };
        let mark = self.mark_of(conversation_id);
        if let Err(problem) = fs::write(&mark, "") {
            tracing::warn!(%problem, "could not mark the files of a conversation");
        }
        if let Err(problem) = delete.await {
            let _ = fs::remove_file(&mark);
            return Err(problem);
        }
        let _ = tokio::task::spawn_blocking(move || remove(&folder, &mark)).await;
        Ok(())
    }

    /// Finishes what an earlier run could not delete.
    pub async fn tidy(&self, store: &dyn Store) {
        let marks = fs::read_dir(&self.folder).into_iter().flatten().flatten();
        for mark in marks {
            let name = mark.file_name();
            let id = name.to_str().and_then(|name| name.strip_suffix(GONE));
            let Some(folder) = id.and_then(|id| self.folder_of(id)) else {
                continue;
            };
            match store.conversation(id.unwrap_or_default()).await {
                Err(StoreError::NotFound) => remove(&folder, &mark.path()),
                Ok(_) => {
                    let _ = fs::remove_file(mark.path());
                }
                Err(problem) => tracing::warn!(%problem, "deleted files wait for the next start"),
            }
        }
    }
}

fn remove(folder: &Path, mark: &Path) {
    let removed = match fs::remove_dir_all(folder) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        other => other,
    };
    if let Err(problem) = removed.and_then(|()| fs::remove_file(mark)) {
        tracing::warn!(%problem, "files of a deleted conversation stay until the next start");
    }
}

/// Answers `file.add`.
pub(crate) async fn add(state: &HostState, part: Part) -> ServerMessage {
    state.inbox.add(state.engine.store(), part).await
}

pub(crate) async fn delete_conversation(state: &HostState, id: &str) -> Result<(), EngineError> {
    let delete = state.engine.delete_conversation(id);
    state.inbox.delete_with(id, delete).await
}

#[cfg(test)]
mod tests;
