use std::{
    fmt::Write as _,
    fs::{self, File},
    io::{self, Read},
    path::Path,
    sync::Arc,
};

use async_trait::async_trait;
use loki_core::slots::{Tool, ToolError, ToolOutput, ToolSpec};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{
    documents::{self, Kept, Version},
    failed,
    folders::Places,
    off_thread, page, written_path,
};

const MAX_ENTRIES: usize = 200;
const MAX_FILE_BYTES: u64 = 20 * 1024 * 1024;

pub(super) struct ListFolder(pub Arc<Places>);

pub(super) struct ReadFile {
    places: Arc<Places>,
    kept: Arc<Kept>,
}

#[derive(Deserialize)]
struct Target {
    #[serde(deserialize_with = "written_path")]
    path: std::path::PathBuf,
}

#[derive(Deserialize)]
struct Asked {
    #[serde(deserialize_with = "written_path")]
    path: std::path::PathBuf,
    #[serde(default, deserialize_with = "page::number")]
    offset: Option<usize>,
    #[serde(default, deserialize_with = "page::number")]
    skip: Option<usize>,
}

fn list(folder: &Path) -> io::Result<String> {
    let mut names = Vec::new();
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        let mark = if entry.file_type()?.is_dir() { "/" } else { "" };
        names.push(format!("{}{mark}", entry.file_name().to_string_lossy()));
    }
    names.sort_unstable();
    let more = names.len().saturating_sub(MAX_ENTRIES);
    names.truncate(MAX_ENTRIES);
    let mut text = names.join("\n");
    if more > 0 {
        let _ = write!(text, "\n[{more} more; search_files finds them by name]");
    }
    if text.is_empty() {
        text.push_str("the folder is empty");
    }
    Ok(text)
}

/// The whole file, if it is one, with what tells this version of it apart.
pub(super) fn load(path: &Path, most: u64) -> Result<(Version, Vec<u8>), ToolError> {
    let about = fs::metadata(path).map_err(|error| failed(&error))?;
    if about.is_dir() {
        return Err(ToolError("this is a folder; use list_folder".into()));
    }
    // A pipe or device could block forever.
    if !about.is_file() {
        return Err(ToolError("this is not a file".into()));
    }
    let too_large = || ToolError(format!("this file is larger than {} MB", most >> 20));
    if about.len() > most {
        return Err(too_large());
    }
    let mut bytes = Vec::new();
    File::open(path)
        .and_then(|file| file.take(most + 1).read_to_end(&mut bytes))
        .map_err(|error| failed(&error))?;
    if bytes.len() as u64 > most {
        return Err(too_large());
    }
    let version = Version {
        path: path.to_owned(),
        bytes: about.len(),
        changed: about.modified().ok(),
    };
    Ok((version, bytes))
}

/// What reading comes to at first: the text, or a document that takes longer.
enum Found {
    Text(Arc<str>),
    Document(Version, Vec<u8>),
}

impl ReadFile {
    pub fn new(places: Arc<Places>) -> Self {
        Self {
            places,
            kept: Arc::default(),
        }
    }

    async fn text_at(&self, path: std::path::PathBuf) -> Result<Arc<str>, ToolError> {
        let (places, kept) = (Arc::clone(&self.places), Arc::clone(&self.kept));
        let found = off_thread(move || {
            let (version, bytes) = load(&places.resolve(&path)?, MAX_FILE_BYTES)?;
            if let Some(text) = kept.get(&version) {
                return Ok(Found::Text(text));
            }
            if documents::is_document(&bytes) {
                return Ok(Found::Document(version, bytes));
            }
            let text = documents::read(bytes).map_err(ToolError)?;
            Ok(Found::Text(text.into()))
        });
        match found.await? {
            Found::Text(text) => Ok(text),
            Found::Document(version, bytes) => {
                let read = documents::read_apart(&version.path, bytes).await;
                let text: Arc<str> = read.map_err(ToolError)?.into();
                self.kept.put(version, &text);
                Ok(text)
            }
        }
    }
}

#[async_trait]
impl Tool for ListFolder {
    fn spec(&self) -> Option<ToolSpec> {
        let folders = &self.0.folders;
        if folders.all().is_empty() {
            return None;
        }
        let about = format!(
            "Lists what is in a folder. A picture there can be shown by its full path. \
             Open folders: {}",
            folders.names()
        );
        super::super::spec("list_folder", &about, &[("path", "The full path.")])
    }

    async fn call(&self, arguments: Value) -> Result<ToolOutput, ToolError> {
        let Target { path } = super::super::parse(arguments)?;
        let places = Arc::clone(&self.0);
        off_thread(move || list(&places.resolve(&path)?).map_err(|error| failed(&error)))
            .await
            .map(ToolOutput::from)
    }
}

#[async_trait]
impl Tool for ReadFile {
    fn spec(&self) -> Option<ToolSpec> {
        let has_folders = !self.places.folders.all().is_empty();
        let from = match (has_folders, self.places.has_inbox()) {
            (true, true) => "in an open folder, or one the user attached (`@` and its path)",
            (true, false) => "in an open folder",
            (false, true) => "that the user attached (`@` and its path)",
            (false, false) => return None,
        };
        Some(ToolSpec {
            name: "read_file".into(),
            description: format!(
                "Reads a text, PDF, Word, Excel or PowerPoint file {from}. A long one comes in \
                 pieces; the last line says how to go on."
            ),
            parameters: json!({
                "type": "object",
                "properties": {
                    "path": { "type": "string", "description": "The full path." },
                    "offset": { "type": "integer", "description": "The line to start at." },
                    "skip": { "type": "integer", "description": "Only as the last line said." },
                },
                "required": ["path"],
            }),
        })
    }

    async fn call(&self, arguments: Value) -> Result<ToolOutput, ToolError> {
        let Asked { path, offset, skip } = super::super::parse(arguments)?;
        let text = self.text_at(path).await?;
        page::page(&text, offset.unwrap_or(1), skip.unwrap_or(0))
            .map(ToolOutput::from)
            .map_err(ToolError)
    }
}
