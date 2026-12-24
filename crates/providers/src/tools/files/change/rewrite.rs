//! Puts a new content into a file that stays the same file. Another one in its
//! place would lose who may read it and where it came from, which Windows
//! keeps with the file. The price is that a power cut can leave half of it, so
//! a copy has to be safe before.

use std::{
    fs::{File, OpenOptions},
    io::{self, Read, Seek, Write},
    path::Path,
};

use crate::tools::files::identity;

fn put(file: &mut File, bytes: &[u8]) -> io::Result<()> {
    file.rewind()?;
    file.write_all(bytes)?;
    file.set_len(bytes.len() as u64)?;
    file.sync_all()
}

/// Whether what was opened is what lies at `path` and still holds `old`. A
/// link put there since the last look would lead elsewhere.
fn is_as_shown(file: &mut File, path: &Path, old: &[u8]) -> io::Result<bool> {
    let mut now = Vec::with_capacity(old.len());
    file.take(old.len() as u64 + 1).read_to_end(&mut now)?;
    let same_place = dunce::canonicalize(path)? == path;
    Ok(now == old && same_place && identity::at(path)?.0 == identity::of(file)?.0)
}

/// An error says what became of the file.
pub(super) fn rewrite(path: &Path, old: &[u8], new: &[u8]) -> Result<(), String> {
    let unchanged = |error: io::Error| format!("nothing was changed: {error}");
    let mut file = OpenOptions::new()
        .read(true)
        .write(true)
        .open(path)
        .map_err(unchanged)?;
    if !is_as_shown(&mut file, path, old).map_err(unchanged)? {
        return Err("nothing was changed: the file is not the one the user saw any more".into());
    }
    put_or_undo(&mut file, old, new)
}

fn put_or_undo(file: &mut File, old: &[u8], new: &[u8]) -> Result<(), String> {
    let Err(error) = put(file, new) else {
        return Ok(());
    };
    match put(file, old) {
        Ok(()) => Err(format!("nothing was changed: {error}")),
        Err(_) => Err(format!(
            "the file may be damaged: {error}. Tell the user that a copy from before is in the \
             `{}` folder of Loki's data",
            super::keep::FOLDER
        )),
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn only_the_file_that_was_shown_is_written() {
        let folder = tempfile::tempdir().unwrap();
        let folder = dunce::canonicalize(folder.path()).unwrap();
        let path = folder.join("a.txt");
        fs::write(&path, "one two three").unwrap();
        rewrite(&path, b"one two three", b"four").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"four");
        assert!(rewrite(&path, b"fou", b"x").is_err());
        assert!(rewrite(&path, b"four five", b"x").is_err());
        #[cfg(unix)]
        {
            let link = folder.join("link.txt");
            std::os::unix::fs::symlink(&path, &link).unwrap();
            assert!(rewrite(&link, b"four", b"x").is_err());
        }
        assert_eq!(fs::read(&path).unwrap(), b"four");
    }

    #[test]
    fn a_damaged_file_is_not_called_unchanged() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("a.txt");
        fs::write(&path, "old").unwrap();
        let mut cannot_write = File::open(&path).unwrap();
        let problem = put_or_undo(&mut cannot_write, b"old", b"new").unwrap_err();
        assert!(problem.contains("may be damaged") && problem.contains("before"));
    }
}
