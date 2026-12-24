use std::{
    fmt::Write as _,
    fs::{self, File},
    io::{self, Read},
    path::{Component, Path, PathBuf, Prefix},
    sync::Arc,
};

use async_trait::async_trait;
use loki_core::slots::{Tool, ToolError, ToolOutput, ToolSpec};
use serde::Deserialize;
use serde_json::Value;

const MAX_ENTRIES: usize = 200;
const MAX_FILE_BYTES: u64 = 64 * 1024;

/// The folders the owner opened to the model, with links resolved.
pub(crate) struct Folders(Vec<PathBuf>);

pub(super) struct ListFolder(pub Arc<Folders>);
pub(super) struct ReadFile(pub Arc<Folders>);

#[derive(Deserialize)]
struct Target {
    path: PathBuf,
}

fn failed(error: &io::Error) -> ToolError {
    ToolError(error.to_string())
}

impl Folders {
    pub fn open(folders: &[PathBuf]) -> Result<Self, String> {
        folders
            .iter()
            .map(|folder| match dunce::canonicalize(folder) {
                Ok(real) if real.is_dir() => Ok(real),
                Ok(_) => Err(format!("folders: {} is not a folder", folder.display())),
                Err(error) => Err(format!("folders: {}: {error}", folder.display())),
            })
            .collect::<Result<_, _>>()
            .map(Self)
    }

    /// On Windows a path can name another computer, and only looking at it
    /// would already make this one introduce itself there.
    fn is_near(&self, path: &Path) -> bool {
        let share = |path: &Path| match path.components().next() {
            Some(Component::Prefix(start)) => match start.kind() {
                Prefix::UNC(host, name) | Prefix::VerbatimUNC(host, name) => {
                    Some((host.to_ascii_lowercase(), name.to_ascii_lowercase()))
                }
                _ => None,
            },
            _ => None,
        };
        match path.components().next() {
            Some(Component::Prefix(start)) => match start.kind() {
                Prefix::Disk(_) | Prefix::VerbatimDisk(_) => true,
                _ => {
                    let wanted = share(path);
                    wanted.is_some() && self.0.iter().any(|folder| share(folder) == wanted)
                }
            },
            _ => true,
        }
    }

    /// Links are followed first, so none can lead outside.
    pub fn resolve(&self, path: &Path) -> Result<PathBuf, ToolError> {
        let outside = || ToolError(format!("only these folders are open: {}", self.names()));
        if !path.is_absolute() || !self.is_near(path) {
            return Err(outside());
        }
        // The same answer for missing and forbidden, which gives nothing away.
        let real = dunce::canonicalize(path).map_err(|_| outside())?;
        if self.0.iter().any(|folder| real.starts_with(folder)) {
            Ok(real)
        } else {
            Err(outside())
        }
    }

    pub fn all(&self) -> &[PathBuf] {
        &self.0
    }

    pub fn names(&self) -> String {
        let names: Vec<_> = self
            .0
            .iter()
            .map(|folder| folder.display().to_string())
            .collect();
        names.join(", ")
    }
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
        let _ = write!(text, "\n[{more} more]");
    }
    if text.is_empty() {
        text.push_str("the folder is empty");
    }
    Ok(text)
}

fn read(path: &Path) -> Result<String, ToolError> {
    // A pipe or device could block forever.
    if !fs::metadata(path)
        .map_err(|error| failed(&error))?
        .is_file()
    {
        return Err(ToolError("this is not a file".into()));
    }
    let mut bytes = Vec::new();
    File::open(path)
        .and_then(|file| file.take(MAX_FILE_BYTES).read_to_end(&mut bytes))
        .map_err(|error| failed(&error))?;
    if bytes.contains(&0) {
        return Err(ToolError("this is not a text file".into()));
    }
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

async fn off_thread<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, ToolError> + Send + 'static,
) -> Result<T, ToolError> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|error| ToolError(error.to_string()))?
}

#[async_trait]
impl Tool for ListFolder {
    fn spec(&self) -> Option<ToolSpec> {
        let about = format!(
            "Lists what is in a folder. A picture there can be shown by its full path. \
             Open folders: {}",
            self.0.names()
        );
        super::spec("list_folder", &about, &[("path", "The full path.")])
    }

    async fn call(&self, arguments: Value) -> Result<ToolOutput, ToolError> {
        let Target { path } = super::parse(arguments)?;
        let folders = Arc::clone(&self.0);
        off_thread(move || list(&folders.resolve(&path)?).map_err(|error| failed(&error)))
            .await
            .map(ToolOutput::from)
    }
}

#[async_trait]
impl Tool for ReadFile {
    fn spec(&self) -> Option<ToolSpec> {
        let about = format!(
            "Reads the start of a text file. Open folders: {}",
            self.0.names()
        );
        super::spec("read_file", &about, &[("path", "The full path.")])
    }

    async fn call(&self, arguments: Value) -> Result<ToolOutput, ToolError> {
        let Target { path } = super::parse(arguments)?;
        let folders = Arc::clone(&self.0);
        off_thread(move || read(&folders.resolve(&path)?))
            .await
            .map(ToolOutput::from)
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn other_computers_are_not_even_asked() {
        let folders = Folders(vec![
            PathBuf::from(r"C:\Pictures"),
            PathBuf::from(r"\\?\UNC\nas\photos\2026"),
        ]);
        for near in [r"C:\Pictures\a.jpg", r"\\?\C:\a.jpg", r"\\NAS\photos\a.jpg"] {
            assert!(folders.is_near(Path::new(near)), "{near}");
        }
        for far in [
            r"\\evil.example\photos\a.jpg",
            "//evil.example/photos/a.jpg",
            r"\\?\UNC\evil.example\photos\a.jpg",
            r"\\.\UNC\evil.example\photos\a.jpg",
            r"\\?\GLOBALROOT\Device\Mup\evil.example\a.jpg",
            r"\\.\pipe\a",
        ] {
            assert!(!folders.is_near(Path::new(far)), "{far}");
        }
    }
}
