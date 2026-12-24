//! Where the model may look, and where it may not.

use std::{
    fs::Metadata,
    path::{Component, Path, PathBuf, Prefix},
};

use loki_core::slots::ToolError;

use super::identity;
use crate::tools::signs::is_deceiving;

/// The folders the owner opened to the model, with links resolved.
pub(crate) struct Folders(Vec<PathBuf>);

/// Everything that can be read: the open folders and what users handed over.
/// Loki's own data stays closed, even inside an open folder.
pub(super) struct Places {
    pub folders: Folders,
    data_dir: PathBuf,
    inbox: PathBuf,
}

/// On Windows a path can name another computer, and only looking at it would
/// already make this one introduce itself there.
fn is_near<'a>(path: &Path, mut open: impl Iterator<Item = &'a PathBuf>) -> bool {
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
                wanted.is_some() && open.any(|folder| share(folder) == wanted)
            }
        },
        _ => true,
    }
}

/// Names that Windows takes for something else: a device, a hidden second
/// content of a file (`a.txt:b`), or the same name without its last dots.
pub(super) fn is_trap(name: &str) -> bool {
    const DEVICES: [&str; 6] = ["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"];
    let stem = name.split('.').next().unwrap_or_default().trim_end();
    let stem = stem.to_uppercase();
    let is_port = |start: &str| {
        let number = stem.strip_prefix(start).map(|rest| rest.chars());
        number.is_some_and(|mut rest| {
            rest.next()
                .is_some_and(|digit| "0123456789¹²³".contains(digit))
                && rest.next().is_none()
        })
    };
    name.contains(|char: char| char.is_control() || "<>:\"/\\|?*".contains(char))
        || name.ends_with(['.', ' '])
        || DEVICES.contains(&stem.as_str())
        || is_port("COM")
        || is_port("LPT")
}

fn has_trap(path: &Path) -> bool {
    cfg!(windows)
        && path.components().any(|part| match part {
            Component::Normal(name) => is_trap(&name.to_string_lossy()),
            _ => false,
        })
}

/// Hidden by a mark of the system instead of by its name.
#[cfg(windows)]
fn is_marked_hidden(about: &Metadata) -> bool {
    const HIDDEN: u32 = 0x2;
    std::os::windows::fs::MetadataExt::file_attributes(about) & HIDDEN != 0
}
#[cfg(target_os = "macos")]
fn is_marked_hidden(about: &Metadata) -> bool {
    const HIDDEN: u32 = 0x8000;
    std::os::macos::fs::MetadataExt::st_flags(about) & HIDDEN != 0
}
#[cfg(not(any(windows, target_os = "macos")))]
fn is_marked_hidden(_: &Metadata) -> bool {
    false
}

pub(super) fn is_hidden(name: &str, about: Option<&Metadata>) -> bool {
    name.starts_with('.') || about.is_some_and(is_marked_hidden)
}

/// Whether the content lies on a cloud drive, so that reading would fetch it.
#[cfg(windows)]
pub(super) fn is_elsewhere(about: &Metadata) -> bool {
    const RECALLED_WHEN_READ: u32 = 0x0040_0000;
    std::os::windows::fs::MetadataExt::file_attributes(about) & RECALLED_WHEN_READ != 0
}
#[cfg(target_os = "macos")]
pub(super) fn is_elsewhere(about: &Metadata) -> bool {
    const DATALESS: u32 = 0x4000_0000;
    std::os::macos::fs::MetadataExt::st_flags(about) & DATALESS != 0
}
#[cfg(not(any(windows, target_os = "macos")))]
pub(super) fn is_elsewhere(_: &Metadata) -> bool {
    false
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

    /// Leaves out what is not there: a disk that is away must not keep Loki
    /// from starting.
    pub fn present(folders: &[PathBuf]) -> Self {
        let mut open: Vec<PathBuf> = Vec::new();
        for folder in folders {
            match Self::open(std::slice::from_ref(folder)) {
                Ok(Self(real)) => {
                    let new = real.into_iter().filter(|folder| !open.contains(folder));
                    open = open.iter().cloned().chain(new).collect();
                }
                Err(problem) => tracing::warn!(%problem, "a folder stays closed"),
            }
        }
        Self(open)
    }

    fn outside(&self) -> ToolError {
        ToolError(match self.0.is_empty() {
            true => "this file is not open to you".into(),
            // The same for missing and forbidden, which gives nothing away.
            false => format!(
                "nothing by this path is open to you. Use a full path; only these folders are \
                 open: {}",
                self.names()
            ),
        })
    }

    /// Links are followed first, so none can lead outside.
    pub fn resolve(&self, path: &Path) -> Result<PathBuf, ToolError> {
        if !path.is_absolute() || !is_near(path, self.0.iter()) || has_trap(path) {
            return Err(self.outside());
        }
        let real = dunce::canonicalize(path).map_err(|_| self.outside())?;
        match self.around(&real) {
            Some(_) => Ok(real),
            None => Err(self.outside()),
        }
    }

    /// The innermost open folder that holds `real`.
    fn around(&self, real: &Path) -> Option<&PathBuf> {
        let around = self.0.iter().filter(|folder| real.starts_with(folder));
        around.max_by_key(|folder| folder.components().count())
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

/// A file that may be written, whether it is there yet or not.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Target {
    pub path: PathBuf,
    /// The part of the way that exists.
    pub anchor: PathBuf,
}

impl Target {
    pub fn is_new(&self) -> bool {
        self.path != self.anchor
    }
}

impl Places {
    pub fn new(folders: Folders, data_dir: &Path, inbox: &Path) -> Result<Self, String> {
        let data_dir = dunce::canonicalize(data_dir)
            .map_err(|error| format!("{}: {error}", data_dir.display()))?;
        Ok(Self {
            folders,
            data_dir,
            inbox: inbox.to_owned(),
        })
    }

    /// Whether anybody handed over a file.
    pub fn has_inbox(&self) -> bool {
        let mut conversations = std::fs::read_dir(&self.inbox).into_iter().flatten();
        conversations.any(|entry| entry.is_ok_and(|entry| entry.path().is_dir()))
    }

    fn is_own(&self, real: &Path) -> bool {
        real.starts_with(&self.data_dir)
    }

    /// Whether `real` is one of Loki's own files under another name.
    pub fn is_linked_to_own(&self, real: &Path) -> bool {
        real.is_file() && identity::is_also_in(real, &self.data_dir)
    }

    /// Whether `real` was handed over in a conversation that still exists.
    fn is_handed_over(&self, real: &Path) -> bool {
        let Ok(inbox) = dunce::canonicalize(&self.inbox) else {
            return false;
        };
        let Ok(inside) = real.strip_prefix(&inbox) else {
            return false;
        };
        let conversation = inside.components().next();
        conversation.is_some_and(|name| {
            let mut mark = name.as_os_str().to_owned();
            mark.push(super::GONE);
            !inbox.join(mark).exists()
        })
    }

    /// The real path of something that may be read.
    pub fn resolve(&self, path: &Path) -> Result<PathBuf, ToolError> {
        let open = self.folders.0.iter().chain([&self.inbox]);
        if path.is_absolute() && is_near(path, open) && !has_trap(path) {
            let real = dunce::canonicalize(path);
            if let Some(real) = real.ok().filter(|real| self.is_handed_over(real)) {
                return Ok(real);
            }
        }
        let real = self.folders.resolve(path)?;
        match self.is_own(&real) || self.is_linked_to_own(&real) {
            true => Err(self.folders.outside()),
            false => Ok(real),
        }
    }

    /// Whether a search should look at `real`, a folder or file on its way.
    pub fn is_open(&self, real: &Path) -> bool {
        !self.is_own(real) || self.is_handed_over(real)
    }

    /// Where a change to `path` would really go. Creates nothing.
    pub fn writable(&self, path: &Path) -> Result<Target, ToolError> {
        let refuse = |why: &str| Err(ToolError(format!("path: {why}")));
        if !path.is_absolute() || !is_near(path, self.folders.0.iter()) || !is_plain(path) {
            return Err(self.folders.outside());
        }
        if has_trap(path) {
            return refuse("this name cannot be used on Windows");
        }
        let mut missing = Vec::new();
        let mut there = path;
        let anchor = loop {
            match dunce::canonicalize(there) {
                Ok(real) => break real,
                // A link to nowhere: writing would create what it points to.
                Err(_) if there.symlink_metadata().is_ok() => return Err(self.folders.outside()),
                Err(_) => {}
            }
            let (Some(name), Some(parent)) = (there.file_name(), there.parent()) else {
                return Err(self.folders.outside());
            };
            missing.push(name);
            there = parent;
        };
        if self.is_handed_over(&anchor) {
            return refuse("files that the user attached can only be read");
        }
        let around = self.folders.around(&anchor);
        let Some(folder) = around.filter(|_| !self.is_own(&anchor)) else {
            return Err(self.folders.outside());
        };
        let path = missing
            .iter()
            .rev()
            .fold(anchor.clone(), |path, name| path.join(name));
        if self.is_own(&path) || self.is_linked_to_own(&path) {
            return Err(self.folders.outside());
        }
        let inside = path.strip_prefix(folder).unwrap_or(&path);
        if inside.to_string_lossy().contains(is_unseen) {
            return refuse("this name has characters that cannot be seen. Leave them out");
        }
        if is_in_hidden(folder, &path) {
            return refuse("hidden files and folders, such as .git, cannot be changed");
        }
        if anchor != path && !anchor.is_dir() {
            return refuse("a part of it is a file, not a folder");
        }
        Ok(Target { path, anchor })
    }
}

/// Whether nothing in it leads back up.
fn is_plain(path: &Path) -> bool {
    let mut parts = path.components();
    parts.all(|part| !matches!(part, Component::ParentDir | Component::CurDir))
}

fn is_unseen(char: char) -> bool {
    char.is_control() || is_deceiving(char)
}

/// Whether anything on the way from `folder` to `path` is hidden.
fn is_in_hidden(folder: &Path, path: &Path) -> bool {
    let inside = path.strip_prefix(folder).unwrap_or(path);
    let mut way = folder.to_owned();
    inside.components().any(|part| {
        way.push(part);
        let name = part.as_os_str().to_string_lossy();
        is_hidden(&name, way.metadata().ok().as_ref())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_the_names_that_windows_reads_differently() {
        for trap in [
            "a.txt:b", "CON", "con.txt", "nul", "COM1", "lpt9.log", "COM¹", "a.", "a ", "a?",
            "Aux .txt",
        ] {
            assert!(is_trap(trap), "{trap}");
        }
        for plain in [
            "a.txt",
            "console.log",
            "COM10",
            "communal",
            "筆記 (2).md",
            ".git",
        ] {
            assert!(!is_trap(plain), "{plain}");
        }
    }

    #[test]
    fn a_folder_that_is_away_stays_closed_and_harms_nothing() {
        let here = tempfile::tempdir().unwrap();
        let away = here.path().join("away");
        let folders = [away, here.path().to_owned(), here.path().join(".")];
        assert!(Folders::open(&folders).is_err());
        assert_eq!(Folders::present(&folders).all().len(), 1);
    }

    #[cfg(windows)]
    #[test]
    fn other_computers_are_not_even_asked() {
        let open = [
            PathBuf::from(r"C:\Pictures"),
            PathBuf::from(r"\\?\UNC\nas\photos\2026"),
        ];
        for near in [r"C:\Pictures\a.jpg", r"\\?\C:\a.jpg", r"\\NAS\photos\a.jpg"] {
            assert!(is_near(Path::new(near), open.iter()), "{near}");
        }
        for far in [
            r"\\evil.example\photos\a.jpg",
            "//evil.example/photos/a.jpg",
            r"\\?\UNC\evil.example\photos\a.jpg",
            r"\\.\UNC\evil.example\photos\a.jpg",
            r"\\?\GLOBALROOT\Device\Mup\evil.example\a.jpg",
            r"\\.\pipe\a",
        ] {
            assert!(!is_near(Path::new(far), open.iter()), "{far}");
        }
    }
}
