//! Copies of files as they were before a change.

use std::{
    fs::{self, File, Metadata},
    io::{self, Write},
    path::{Path, PathBuf},
};

use chrono::Local;

pub(super) const FOLDER: &str = "before";
const MAX_KEPT: usize = 200;
const MAX_KEPT_BYTES: u64 = 200 * 1024 * 1024;
const MAX_PLACE_CHARS: usize = 80;

/// Says when and where from, so that a person finds the right one.
fn name_for(path: &Path) -> String {
    let place = path.parent().unwrap_or(path).to_string_lossy();
    let place: Vec<char> = place
        .chars()
        .map(|char| if char.is_alphanumeric() { char } else { '_' })
        .collect();
    let end = &place[place.len().saturating_sub(MAX_PLACE_CHARS)..];
    let when = Local::now().format("%Y%m%d-%H%M%S-%6f");
    format!(
        "{when} {}",
        end.iter().collect::<String>().trim_matches('_')
    )
}

/// Each copy has a folder of its own and its old name. It is safe on the disk
/// when this returns.
pub(super) fn keep(before: &Path, path: &Path, bytes: &[u8], about: &Metadata) -> io::Result<()> {
    let folder = before.join(name_for(path));
    fs::create_dir_all(&folder)?;
    let copy = folder.join(path.file_name().unwrap_or_default());
    let file = File::create(&copy)?;
    // First, so that what only its owner may read is never open to others.
    fs::set_permissions(&copy, about.permissions())?;
    fill(file, bytes)?;
    // The copy counts; old ones can also go next time.
    if let Err(error) = tidy(before) {
        tracing::warn!(%error, "old copies of changed files stay");
    }
    Ok(())
}

pub(super) fn fill(mut file: File, bytes: &[u8]) -> io::Result<()> {
    file.write_all(bytes)?;
    file.sync_all()
}

fn size_of(folder: &Path) -> io::Result<u64> {
    fs::read_dir(folder)?
        .map(|entry| Ok(entry?.metadata()?.len()))
        .sum()
}

fn tidy(before: &Path) -> io::Result<()> {
    let mut copies: Vec<PathBuf> = fs::read_dir(before)?
        .map(|entry| Ok(entry?.path()))
        .collect::<io::Result<_>>()?;
    // The names begin with the time.
    copies.sort_unstable_by(|a, b| b.cmp(a));
    let mut bytes = 0;
    for (index, copy) in copies.iter().enumerate() {
        bytes += size_of(copy)?;
        if index > 0 && (index >= MAX_KEPT || bytes > MAX_KEPT_BYTES) {
            fs::remove_dir_all(copy)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_newest_copies_stay() {
        let folder = tempfile::tempdir().unwrap();
        let before = folder.path().join(FOLDER);
        for number in 0..MAX_KEPT + 5 {
            let old = before.join(format!("20200101-000000-{number:03} x"));
            fs::create_dir_all(&old).unwrap();
            fs::write(old.join("a.txt"), "old").unwrap();
        }
        let path = folder.path().join("筆記.txt");
        fs::write(&path, "now").unwrap();
        keep(&before, &path, b"now", &path.metadata().unwrap()).unwrap();

        let mut names: Vec<_> = fs::read_dir(&before)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        assert_eq!(names.len(), MAX_KEPT);
        assert_eq!(names[0], "20200101-000000-006 x");
        let newest = before.join(names.last().unwrap()).join("筆記.txt");
        assert_eq!(fs::read_to_string(newest).unwrap(), "now");
    }
}
