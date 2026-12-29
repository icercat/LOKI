//! Path checks shared by discovery and the last check before removal.
//! Treat even saved grants and environment overrides as untrusted input.
use same_file::Handle;
use std::{
    env,
    fs::{self, File},
    io,
    os::windows::fs::{MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
};

const REPARSE_POINT: u32 = 0x400;
const OPEN_DIRECTORY: u32 = 0x0200_0000 | 0x0020_0000; // BACKUP_SEMANTICS | OPEN_REPARSE_POINT
const READ_ATTRIBUTES: u32 = 0x80;

fn invalid() -> io::Error {
    io::Error::from(io::ErrorKind::InvalidInput)
}

pub fn ordinary(meta: &fs::Metadata) -> bool {
    meta.file_attributes() & REPARSE_POINT == 0
}

// Compare components, never string prefixes (Games vs GamesOld). Discovery
// also checks the canonical spelling to reject short names and drive aliases.
pub fn key(path: &Path) -> PathBuf {
    let s = path.to_string_lossy().replace('/', "\\");
    PathBuf::from(s.strip_prefix(r"\\?\").unwrap_or(&s).to_lowercase())
}

pub fn overlaps(a: &Path, b: &Path) -> bool {
    let (a, b) = (key(a), key(b));
    a.starts_with(&b) || b.starts_with(&a)
}

fn local(path: &Path, drives: &str) -> bool {
    let Some(s) = path.to_str() else { return false };
    let s = s.replace('/', "\\");
    let [drive, b':', b'\\', ..] = *s.as_bytes() else {
        return false;
    };
    if !drive.is_ascii_alphabetic() || !drives.as_bytes().contains(&drive.to_ascii_uppercase()) {
        return false;
    }
    let rest = s[3..].trim_end_matches('\\');
    !rest.is_empty() && !rest.split('\\').any(|part| {
        part.is_empty() || part.ends_with(['.', ' ']) || part.contains([':', '*', '?', '"', '<', '>', '|'])
            || part.chars().any(|c| c.is_control() || matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}'))
    })
}

pub struct Guard {
    drives: String,
    home: PathBuf,
    // Protect these roots and their ancestors, while allowing subfolders.
    roots: Vec<PathBuf>,
    // These trees are never eligible for external cleanup.
    reserved: Vec<PathBuf>,
    install: PathBuf,
}

impl Guard {
    pub fn new(drives: String, scratch: &Path) -> io::Result<Self> {
        let need = |p: Option<PathBuf>| p.ok_or_else(invalid);
        let install = env::current_exe()?.parent().ok_or_else(invalid)?.to_owned();
        let home = need(dirs::home_dir())?;
        let mut roots = vec![home.clone(), env::temp_dir()];
        roots.extend(
            [
                dirs::desktop_dir(),
                dirs::document_dir(),
                dirs::download_dir(),
                dirs::picture_dir(),
                dirs::audio_dir(),
                dirs::video_dir(),
                dirs::public_dir(),
                dirs::template_dir(),
            ]
            .into_iter()
            .flatten(),
        );
        let mut reserved = vec![
            home.join("AppData"),
            need(dirs::data_dir())?,
            need(dirs::data_local_dir())?,
            home.join(".ssh"),
            home.join(".codex"),
            home.join(".aws"),
            home.join(".gnupg"),
        ];
        for name in [
            "SystemRoot",
            "ProgramData",
            "ProgramFiles",
            "ProgramFiles(x86)",
            "ProgramW6432",
            "PUBLIC",
            "OneDrive",
            "OneDriveConsumer",
            "OneDriveCommercial",
            "CODEX_HOME",
        ] {
            if let Some(dir) = env::var_os(name).filter(|d| !d.is_empty()) {
                reserved.push(PathBuf::from(dir));
            }
        }
        roots.push(scratch.to_owned());
        Ok(Self {
            drives,
            home: key(&home),
            roots,
            reserved,
            install,
        })
    }

    pub fn check(&self, path: &Path, external: bool) -> io::Result<Handle> {
        if !local(path, &self.drives) {
            return Err(invalid());
        }
        let k = key(path);
        if key(&self.install).starts_with(&k)
            || self.roots.iter().any(|r| key(r).starts_with(&k))
            || (external
                && (overlaps(&self.install, path)
                    || self.reserved.iter().any(|r| overlaps(r, path))
                    || system_tree(&k, &self.home)))
        {
            return Err(invalid());
        }
        // Walk from the drive down, before doing any operation that follows links.
        for dir in path.ancestors().collect::<Vec<_>>().into_iter().rev() {
            let meta = dir.symlink_metadata()?;
            if !meta.is_dir() || !ordinary(&meta) {
                return Err(invalid());
            }
        }
        if key(&path.canonicalize()?) != k {
            return Err(invalid());
        }
        Handle::from_path(path)
    }
}

fn system_tree(k: &Path, home: &Path) -> bool {
    let mut parts = k.components().skip(2);
    let Some(top) = parts.next().and_then(|p| p.as_os_str().to_str()) else {
        return true;
    };
    matches!(
        top,
        "windows"
            | "program files"
            | "program files (x86)"
            | "programdata"
            | "recovery"
            | "$recycle.bin"
            | "system volume information"
            | "windows.old"
            | "documents and settings"
            | "boot"
            | "efi"
    ) || (top == "users" && (parts.count() < 2 || !k.starts_with(home)))
}

// Deny rename/delete sharing for all intermediate directories until this
// operation finishes. Keep a separate identity handle on the selected root.
pub fn pin_parents(path: &Path) -> io::Result<Vec<File>> {
    let parents = path.ancestors().skip(1).collect::<Vec<_>>();
    let mut pins = Vec::new();
    for dir in parents.into_iter().rev().skip(1) {
        let file = File::options()
            .access_mode(READ_ATTRIBUTES)
            .share_mode(3)
            .custom_flags(OPEN_DIRECTORY)
            .open(dir)?;
        if !ordinary(&file.metadata()?) {
            return Err(invalid());
        }
        pins.push(file);
    }
    Ok(pins)
}

// Do not follow junctions, mount points, cloud placeholders or symlinks,
// even nested ones. std's remove_dir_all additionally resists link swaps.
pub fn check_tree(path: &Path) -> io::Result<()> {
    let mut stack = vec![path.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let meta = dir.symlink_metadata()?;
        if !ordinary(&meta) || !meta.is_dir() {
            return Err(invalid());
        }
        for item in fs::read_dir(dir)? {
            let item = item?;
            let meta = item.metadata()?;
            if !ordinary(&meta) {
                return Err(invalid());
            }
            if meta.is_dir() {
                stack.push(item.path());
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_absolute_unambiguous_local_subfolders() {
        assert!(local(Path::new(r"F:\遊戲\Mods"), "CF"));
        for path in [
            r"F:\",
            r"F:relative",
            r".\test",
            r"\\host\share\x",
            r"\\?\F:\work",
            r"Z:\mapped",
            r"F:\work\..\other",
            r"F:\work\.\x",
            r"F:\work:stream",
            r"F:\work. ",
            "F:\\safe\u{202e}cod",
            r"F:\folder\*",
        ] {
            assert!(!local(Path::new(path), "CF"), "{path}");
        }
    }

    #[test]
    fn protect_system_trees_and_compare_by_component() {
        let home = key(Path::new(r"F:\Users\Me"));
        let protected = |path| system_tree(&key(Path::new(path)), &home);
        assert!(protected(r"C:\Windows\System32"));
        assert!(protected(r"F:\Users\Other"));
        assert!(protected(r"F:\Users\Other\Documents"));
        assert!(!protected(r"F:\Users\Me\Games"));
        let p = Path::new(r"f:\Data");
        assert!(overlaps(p, Path::new(r"\\?\F:\DATA\logs")));
        assert!(!overlaps(p, Path::new(r"F:\database")));
    }
}
