//! The caller supplies the active local personality path and serializes updates.
//! Keep the bytes used for comparison and backup separate from prompt formatting.
use sha2::{Digest, Sha256};
use std::{
    fs::{self, OpenOptions},
    io::{ErrorKind, Read, Write},
    path::{self, Component, Path, PathBuf},
};
use tempfile::NamedTempFile;

const PERSONALITY: &str = "personality.md";
const SYSTEM: &str = "system_prompt.md";
const BACKUPS: &str = "prompt-backups";
const LIMIT: usize = 64 * 1024;
const INVALID_PATH: &str = "提示詞路徑不安全，請確認檔案與上層資料夾沒有連結";
const READ_ERROR: &str = "無法讀取提示詞檔案，請確認檔案與權限";
const WRITE_ERROR: &str = "無法儲存提示詞，請確認資料夾權限及可用空間";
const BACKUP_ERROR: &str = "無法備份原有提示詞，未套用變更";
const TOO_LARGE: &str = "個性與系統提示詞各不得超過 64 KiB";
const STALE: &str = "伺服器的提示詞已變更，請重新讀取後再同步";

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PromptDocs {
    pub personality: String,
    pub system_prompt: String,
}

impl PromptDocs {
    pub fn validate(&self) -> Result<(), String> {
        for text in [&self.personality, &self.system_prompt] {
            if text.len() > LIMIT {
                return Err(TOO_LARGE.into());
            }
            if text.contains('\0') {
                return Err("提示詞不可包含空字元".into());
            }
        }
        if self.personality.trim().is_empty() {
            return Err("個性設定不可空白".into());
        }
        Ok(())
    }

    /// Each field is prefixed with its UTF-8 byte length as a big-endian u64.
    pub fn revision(&self) -> String {
        let mut hash = Sha256::new();
        for text in [&self.personality, &self.system_prompt] {
            hash.update((text.len() as u64).to_be_bytes());
            hash.update(text.as_bytes());
        }
        format!("{:x}", hash.finalize())
    }

    pub fn combined(&self) -> String {
        match (self.personality.trim(), self.system_prompt.trim()) {
            ("", text) | (text, "") => text.to_owned(),
            (personality, system) => format!("{personality}\n\n{system}"),
        }
    }
}

fn absolute(path: &Path) -> Result<PathBuf, String> {
    if path.components().any(|part| part == Component::ParentDir) {
        return Err(INVALID_PATH.into());
    }
    let path = path::absolute(path).map_err(|_| INVALID_PATH)?;
    #[cfg(windows)]
    for part in path.components() {
        use std::path::Prefix;
        match part {
            Component::Prefix(p)
                if !matches!(p.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)) =>
            {
                return Err(INVALID_PATH.into());
            }
            Component::Normal(s) if s.to_string_lossy().contains(':') => {
                return Err(INVALID_PATH.into());
            }
            _ => {}
        }
    }
    Ok(path)
}

fn linked(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    if std::os::windows::fs::MetadataExt::file_attributes(meta) & 0x400 != 0 {
        return true; // FILE_ATTRIBUTE_REPARSE_POINT also covers junctions.
    }
    meta.is_symlink()
}

// Inspect each component before entering it. Canonicalizing first would hide links.
fn directory(path: &Path) -> Result<(), String> {
    for dir in path.ancestors().collect::<Vec<_>>().into_iter().rev() {
        let meta = dir.symlink_metadata().map_err(|_| INVALID_PATH)?;
        if !meta.is_dir() || linked(&meta) {
            return Err(INVALID_PATH.into());
        }
    }
    Ok(())
}

struct Files {
    folder: PathBuf,
    personality: PathBuf,
    system: PathBuf,
}

impl Files {
    fn new(folder: &Path, personality: Option<&Path>) -> Result<Self, String> {
        let folder = absolute(folder)?;
        let personality = match personality {
            Some(path) => absolute(path)?,
            None => folder.join(PERSONALITY),
        };
        if personality.file_name() != Some(PERSONALITY.as_ref()) {
            return Err(INVALID_PATH.into());
        }
        Ok(Self {
            system: folder.join(SYSTEM),
            personality,
            folder,
        })
    }

    fn load(&self) -> Result<(PromptDocs, bool), String> {
        let personality = text(&self.personality)?.ok_or("找不到目前的個性設定檔")?;
        let system = text(&self.system)?;
        let present = system.is_some();
        let docs = PromptDocs {
            personality,
            system_prompt: system.unwrap_or_default(),
        };
        docs.validate()?;
        Ok((docs, present))
    }
}

fn text(path: &Path) -> Result<Option<String>, String> {
    directory(path.parent().ok_or(INVALID_PATH)?)?;
    let meta = match path.symlink_metadata() {
        Ok(meta) => meta,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(READ_ERROR.into()),
    };
    if linked(&meta) || !meta.is_file() {
        return Err(INVALID_PATH.into());
    }
    if meta.len() > LIMIT as u64 {
        return Err(TOO_LARGE.into());
    }
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    std::os::windows::fs::OpenOptionsExt::custom_flags(&mut options, 0x0020_0000); // OPEN_REPARSE_POINT
    let file = options.open(path).map_err(|_| READ_ERROR)?;
    let opened = file.metadata().map_err(|_| READ_ERROR)?;
    if !opened.is_file() || linked(&opened) {
        return Err(INVALID_PATH.into());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if opened.nlink() != 1 || opened.dev() != meta.dev() || opened.ino() != meta.ino() {
            return Err(INVALID_PATH.into());
        }
    }
    let mut bytes = Vec::new();
    file.take(LIMIT as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| READ_ERROR)?;
    if bytes.len() > LIMIT {
        return Err(TOO_LARGE.into());
    }
    String::from_utf8(bytes)
        .map(Some)
        .map_err(|_| "提示詞檔案必須使用 UTF-8 編碼".into())
}

/// The override comes from HostOptions, never from a sync request.
pub fn read(folder: &Path, personality: Option<&Path>) -> Result<PromptDocs, String> {
    Files::new(folder, personality)?
        .load()
        .map(|(docs, _)| docs)
}

fn stage(path: &Path, contents: &str) -> Result<NamedTempFile, String> {
    let parent = path.parent().ok_or(INVALID_PATH)?;
    directory(parent)?;
    let mut file = NamedTempFile::new_in(parent).map_err(|_| WRITE_ERROR)?;
    file.write_all(contents.as_bytes())
        .map_err(|_| WRITE_ERROR)?;
    file.as_file().sync_all().map_err(|_| WRITE_ERROR)?;
    Ok(file)
}

fn backup(folder: &Path, docs: &PromptDocs, present: bool) -> Result<String, String> {
    let root = folder.join(BACKUPS);
    directory(folder)?;
    let dirs = &mut fs::DirBuilder::new();
    let mut unique = tempfile::Builder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
        dirs.mode(0o700);
        unique.permissions(fs::Permissions::from_mode(0o700));
    }
    if let Err(e) = dirs.create(&root)
        && e.kind() != ErrorKind::AlreadyExists
    {
        return Err(BACKUP_ERROR.into());
    }
    directory(&root)?;
    let dir = unique
        .prefix("sync-")
        .rand_bytes(16)
        .tempdir_in(&root)
        .map_err(|_| BACKUP_ERROR)?;
    let system = if present {
        SYSTEM
    } else {
        "system_prompt.md.absent"
    };
    for (name, contents) in [
        (PERSONALITY, &docs.personality),
        (system, &docs.system_prompt),
    ] {
        let path = dir.path().join(name);
        stage(&path, contents)?
            .persist_noclobber(&path)
            .map_err(|_| BACKUP_ERROR)?;
    }
    #[cfg(unix)]
    for path in [dir.path(), &root, folder] {
        fs::File::open(path)
            .and_then(|f| f.sync_all())
            .map_err(|_| BACKUP_ERROR)?;
    }
    let name = dir
        .path()
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or(BACKUP_ERROR)?
        .to_owned();
    let _ = dir.keep();
    Ok(name)
}

fn publish(path: &Path, expected: Option<&str>, staged: NamedTempFile) -> Result<(), String> {
    if text(path)?.as_deref() != expected {
        return Err(STALE.into());
    }
    if expected.is_some() {
        staged.persist(path)
    } else {
        staged.persist_noclobber(path)
    }
    .map(|_| ())
    .map_err(|_| WRITE_ERROR.into())
}

/// Caller holds the host's prompt lock. A successful change returns the backup ID.
pub fn replace(
    folder: &Path,
    personality: Option<&Path>,
    expected: &str,
    next: &PromptDocs,
) -> Result<Option<String>, String> {
    next.validate()?;
    let files = Files::new(folder, personality)?;
    if !files.personality.starts_with(&files.folder)
        || files.personality.starts_with(files.folder.join(BACKUPS))
    {
        return Err(INVALID_PATH.into());
    }
    let (old, present) = files.load()?;
    if expected != old.revision() {
        return Err(STALE.into());
    }
    if &old == next {
        return Ok(None);
    }

    // Personality always exists. Publish it first so rollback never needs a delete.
    let first = (old.personality != next.personality)
        .then(|| stage(&files.personality, &next.personality))
        .transpose()?;
    let second = (old.system_prompt != next.system_prompt)
        .then(|| stage(&files.system, &next.system_prompt))
        .transpose()?;
    let rollback = (first.is_some() && second.is_some())
        .then(|| stage(&files.personality, &old.personality))
        .transpose()?;
    let id = backup(&files.folder, &old, present)?;
    if let Some(draft) = first {
        publish(&files.personality, Some(&old.personality), draft)?;
    }
    if let Some(draft) = second
        && let Err(problem) = publish(
            &files.system,
            present.then_some(old.system_prompt.as_str()),
            draft,
        )
    {
        if let Some(undo) = rollback
            && publish(&files.personality, Some(&next.personality), undo).is_err()
        {
            return Err(format!(
                "同步及還原失敗，請從 prompt-backups/{id} 還原提示詞"
            ));
        }
        return Err(problem);
    }
    Ok(Some(id))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn docs(personality: &str, system: &str) -> PromptDocs {
        PromptDocs {
            personality: personality.into(),
            system_prompt: system.into(),
        }
    }

    #[test]
    fn only_the_combined_text_is_trimmed() {
        assert_eq!(docs(" a\r\n", " b ").combined(), "a\n\nb");
        assert_eq!(docs(" a ", "  ").combined(), "a");
        assert_eq!(docs(" ", " b ").combined(), "b");
        let rev = docs("a", "bc").revision();
        assert_eq!(
            rev,
            "3fafa1cf2f19a7c1129beb20cf0983f73a489a221fc0dd2f16d1be292d089205"
        );
        assert_ne!(rev, docs("ab", "c").revision());
        assert_ne!(rev, docs(" a", "bc").revision());
    }

    #[test]
    fn bounded_utf8_documents_only() {
        let limit = "字".repeat(LIMIT / 3) + "a";
        assert!(docs(&limit, &limit).validate().is_ok());
        let long = limit + "a";
        for bad in [
            docs(" \r\n", ""),
            docs("a\0", ""),
            docs("a", "\0"),
            docs(&long, ""),
            docs("a", &long),
        ] {
            assert!(bad.validate().is_err());
        }
        assert!(
            serde_json::from_str::<PromptDocs>(
                r#"{"personality":"a","system_prompt":"","path":"other"}"#
            )
            .is_err()
        );
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        fs::write(root.join(PERSONALITY), "original").unwrap();
        for bytes in [vec![0xff], vec![0], vec![b'x'; LIMIT + 1]] {
            fs::write(root.join(SYSTEM), &bytes).unwrap();
            assert!(read(&root, None).is_err());
            assert!(replace(&root, None, "", &docs("new", "")).is_err());
            assert_eq!(fs::read(root.join(SYSTEM)).unwrap(), bytes);
        }
        assert!(!root.join(BACKUPS).exists());
    }

    #[test]
    fn backup_keeps_exact_active_files_and_distinguishes_absence() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        fs::write(root.join(PERSONALITY), "default").unwrap();
        let theme = root.join("themes").join("selected");
        fs::create_dir_all(&theme).unwrap();
        let active = theme.join(PERSONALITY);
        let path = Some(active.as_path());
        let old = docs("  原文\r\n", "");
        fs::write(&active, &old.personality).unwrap();
        assert_eq!(read(&root, path).unwrap(), old);
        let next = docs("next", "  提示\r\n");
        assert!(replace(&root, path, "stale", &next).is_err());
        assert_eq!(replace(&root, path, &old.revision(), &old).unwrap(), None);
        let backups = root.join(BACKUPS);
        assert!(!backups.exists());
        let change = |before: &PromptDocs, after: &PromptDocs| {
            backups.join(
                replace(&root, path, &before.revision(), after)
                    .unwrap()
                    .unwrap(),
            )
        };
        let first = change(&old, &next);
        assert_eq!(read(&root, path).unwrap(), next);
        assert_eq!(read(&first, None).unwrap(), old);
        assert!(first.join("system_prompt.md.absent").is_file());
        assert!(!first.join(SYSTEM).exists());
        let second = change(&next, &old);
        assert_ne!(first, second);
        assert_eq!(read(&second, None).unwrap(), next);
        let third = change(&old, &next);
        assert_eq!(fs::read(third.join(SYSTEM)).unwrap(), b"");
        assert_eq!(fs::read(root.join(PERSONALITY)).unwrap(), b"default");
    }

    #[test]
    fn external_override_and_blocked_backup_leave_originals_intact() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let external = root.join(PERSONALITY);
        let data = root.join("server");
        fs::create_dir(&data).unwrap();
        fs::write(&external, "old").unwrap();
        fs::write(data.join(PERSONALITY), "old").unwrap();
        let revision = docs("old", "").revision();
        let next = docs("new", "new");
        assert!(replace(&data, Some(&external), &revision, &next).is_err());
        fs::write(data.join(BACKUPS), "occupied").unwrap();
        assert!(replace(&data, None, &revision, &next).is_err());
        assert_eq!(fs::read(external).unwrap(), b"old");
        assert_eq!(read(&data, None).unwrap().revision(), revision);
        assert!(!data.join(SYSTEM).exists());
    }

    #[cfg(unix)]
    #[test]
    fn refuses_links_in_sources_and_backup_paths() {
        use std::os::unix::fs::symlink;
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        fs::write(root.join(PERSONALITY), "old").unwrap();
        symlink(&root, root.join("theme")).unwrap();
        assert!(read(&root, Some(&root.join("theme").join(PERSONALITY))).is_err());
        symlink(&root, root.join(BACKUPS)).unwrap();
        assert!(replace(&root, None, &docs("old", "").revision(), &docs("new", "")).is_err());
        symlink(root.join("missing"), root.join(SYSTEM)).unwrap();
        assert!(read(&root, None).is_err());
        fs::hard_link(root.join(PERSONALITY), root.join("another")).unwrap();
        assert!(text(&root.join(PERSONALITY)).is_err());
    }

    #[cfg(windows)]
    #[test]
    fn locked_second_destination_rolls_back_the_first() {
        use std::os::windows::fs::OpenOptionsExt;
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        fs::write(root.join(PERSONALITY), "old").unwrap();
        fs::write(root.join(SYSTEM), "original").unwrap();
        let _locked = OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(root.join(SYSTEM))
            .unwrap();
        let old = read(&root, None).unwrap();
        assert!(replace(&root, None, &old.revision(), &docs("a", "b")).is_err());
        assert_eq!(read(&root, None).unwrap(), old);
        assert_eq!(fs::read_dir(root.join(BACKUPS)).unwrap().count(), 1);
    }
}
