//! Tells whether two names lead to one file. A second name (a hard link) looks
//! like a file of its own, wherever it lies.

use std::{collections::HashSet, fs, io, path::Path};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) struct Identity {
    volume: u64,
    index: u64,
}

/// With how many names the file has.
#[cfg(unix)]
pub(super) fn of(file: &fs::File) -> io::Result<(Identity, u64)> {
    file.metadata().map(|about| from(&about))
}
#[cfg(unix)]
pub(super) fn at(path: &Path) -> io::Result<(Identity, u64)> {
    fs::metadata(path).map(|about| from(&about))
}
#[cfg(unix)]
fn from(about: &fs::Metadata) -> (Identity, u64) {
    use std::os::unix::fs::MetadataExt;
    let identity = Identity {
        volume: about.dev(),
        index: about.ino(),
    };
    (identity, about.nlink())
}

#[cfg(windows)]
pub(super) fn of(file: &fs::File) -> io::Result<(Identity, u64)> {
    let about = winapi_util::file::information(file)?;
    let identity = Identity {
        volume: about.volume_serial_number(),
        index: about.file_index(),
    };
    Ok((identity, about.number_of_links()))
}
#[cfg(windows)]
pub(super) fn at(path: &Path) -> io::Result<(Identity, u64)> {
    of(&fs::File::open(path)?)
}

/// Every file in a folder. Links are not followed.
fn all_in(folder: &Path) -> HashSet<Identity> {
    let mut waiting = vec![folder.to_owned()];
    let mut found = HashSet::new();
    while let Some(folder) = waiting.pop() {
        for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
            match entry.file_type() {
                Ok(kind) if kind.is_dir() => waiting.push(entry.path()),
                Ok(kind) if kind.is_file() => {
                    found.extend(at(&entry.path()).map(|(identity, _)| identity));
                }
                _ => {}
            }
        }
    }
    found
}

/// Whether the file at `path` is one of those in `folder` under another name.
/// Hardly any file has two names, so the folder is hardly ever looked through.
pub(super) fn is_also_in(path: &Path, folder: &Path) -> bool {
    let known = at(path).ok().filter(|(_, names)| *names > 1);
    known.is_some_and(|(identity, _)| all_in(folder).contains(&identity))
}
