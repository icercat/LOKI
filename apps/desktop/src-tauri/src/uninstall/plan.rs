//! Build the review from this computer only. The webview never supplies paths.
use super::paths::{self, Guard, key};
use loki_server::HostConfig;
use same_file::Handle;
use serde::Serialize;
use std::{
    env,
    fs::{self, File, TryLockError},
    io,
    path::{Path, PathBuf},
    sync::Arc,
};

const HOST_LOCKS: &[&str] = &["server.lock", "loki.lock", "tray.lock"];
const HELPER_LOCKS: &[&str] = &["vision.lock", "voice.lock", "hearing.lock", "memory.lock"];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Local,
    Models,
    Web,
    Token,
    Custom,
    Folder,
}

impl Kind {
    pub fn external(self) -> bool {
        matches!(self, Self::Custom | Self::Folder)
    }
}

#[derive(Clone, Serialize, PartialEq, Eq)]
pub struct Entry {
    pub id: usize,
    pub kind: Kind,
    pub path: String,
    blocked: Option<String>,
    // Keep the original identity alive while the user reviews the list.
    #[serde(skip)]
    identity: Option<Arc<Handle>>,
}

#[derive(Clone, Serialize, PartialEq, Eq)]
pub struct Manifest {
    pub zh: bool,
    pub entries: Vec<Entry>,
    warnings: Vec<String>,
    #[serde(skip)]
    host_busy: bool,
}

pub fn text(zh: bool, traditional: &'static str, english: &'static str) -> &'static str {
    if zh { traditional } else { english }
}

fn missing(e: &io::Error) -> bool {
    e.kind() == io::ErrorKind::NotFound
}

fn existing_file(path: &Path) -> io::Result<Option<fs::Metadata>> {
    match path.symlink_metadata() {
        Ok(m) if paths::ordinary(&m) && m.is_file() => Ok(Some(m)),
        Err(e) if missing(&e) => Ok(None),
        _ => Err(io::ErrorKind::InvalidData.into()),
    }
}

fn lock_files(path: &Path, names: &[&str]) -> io::Result<Vec<File>> {
    let mut locks = vec![];
    for name in names {
        let lock = path.join(name);
        if existing_file(&lock)?.is_some() {
            let file = File::options().read(true).write(true).open(lock)?;
            file.try_lock().map_err(|error| match error {
                TryLockError::WouldBlock => io::Error::from(io::ErrorKind::WouldBlock),
                TryLockError::Error(e) => e,
            })?;
            locks.push(file);
        }
    }
    Ok(locks)
}

fn grants(path: &Path) -> Option<Vec<PathBuf>> {
    let meta = existing_file(&HostConfig::path(path)).ok()??;
    if meta.len() > 2 * 1024 * 1024 {
        return None;
    }
    // look() neither fills in missing files nor resolves remote credentials.
    let config = HostConfig::look(path).ok()?;
    Some(
        config
            .tools
            .folders
            .into_iter()
            .chain(config.commands.folders)
            .collect(),
    )
}

fn recognized(path: &Path, kind: Kind) -> bool {
    let names = match kind {
        Kind::Local => &[
            "app.json",
            "loki.db",
            "loki.lock",
            "remark-pictures.sqlite3",
        ][..],
        Kind::Models => HELPER_LOCKS,
        // Both WebView roots are fixed to this exact bundle identifier.
        Kind::Web => return true,
        _ => return false,
    };
    names
        .iter()
        .any(|name| matches!(existing_file(&path.join(name)), Ok(Some(_))))
}

impl Manifest {
    pub fn discover(guard: &Guard, zh: bool, bundle: &str) -> Self {
        let mut list = Self {
            zh,
            entries: vec![],
            warnings: vec![],
            host_busy: false,
        };
        let mut folders = Vec::new();
        let roaming = dirs::data_dir();
        let local = dirs::data_local_dir();
        for (kind, default, override_name) in [
            (
                Kind::Local,
                roaming.as_ref().map(|p| p.join("Loki Omni")),
                crate::DATA_DIR_ENV,
            ),
            (
                Kind::Models,
                local.as_ref().map(|p| p.join("Loki Omni").join("helpers")),
                "LOKI_OMNI_HELPERS_DIR",
            ),
        ] {
            if let Some(path) = default {
                list.add(guard, path, kind, &mut folders);
            }
            if let Some(path) = env::var_os(override_name).filter(|d| !d.is_empty()) {
                // A custom working directory may contain unrelated personal files.
                list.add(guard, path.into(), Kind::Custom, &mut folders);
            }
        }
        for root in [roaming, local].into_iter().flatten() {
            list.add(guard, root.join(bundle), Kind::Web, &mut folders);
        }
        for path in std::mem::take(&mut folders) {
            list.add(guard, path, Kind::Folder, &mut folders);
        }
        // A standalone host can still be using the helpers even after it has
        // released the download locks. Its granted folders must also stay put.
        if list.host_busy {
            let reason = text(
                zh,
                "請先關閉使用本機資料的 Server，再重新解除安裝。",
                "Close the Server using this profile and restart the uninstaller.",
            );
            for e in &mut list.entries {
                if e.blocked.is_none() && (e.kind.external() || e.kind == Kind::Models) {
                    e.blocked = Some(reason.into());
                }
            }
        }
        list.entries.push(Entry {
            id: list.entries.len(),
            kind: Kind::Token,
            path: format!("Windows Credential Manager · {bundle} / remote-host"),
            blocked: None,
            identity: None,
        });
        list
    }

    fn add(&mut self, guard: &Guard, path: PathBuf, kind: Kind, folders: &mut Vec<PathBuf>) {
        let zh = self.zh;
        let candidate = key(&path);
        if let Some(existing) = self
            .entries
            .iter_mut()
            .find(|e| key(Path::new(&e.path)) == candidate)
        {
            // A grant must never disappear into the "select all Loki data"
            // group, even when a config names a default application folder.
            if kind == Kind::Folder && !existing.kind.external() {
                existing.blocked = Some(
                    text(
                        zh,
                        "此位置也列為授權資料夾，已保留。",
                        "Also listed as a granted folder. Kept.",
                    )
                    .into(),
                );
            }
            return;
        }
        let mut entry = Entry {
            id: self.entries.len(),
            kind,
            path: path.display().to_string(),
            blocked: None,
            identity: None,
        };
        // A grant or override can point to another edition's data or models. Keep
        // it visible for nested selection checks without opening anything there.
        if kind.external() {
            entry.blocked = Some(
                text(
                    zh,
                    "外部資料夾可能與其他版本共用，已保留。",
                    "Kept. External folders may be shared with other editions.",
                )
                .into(),
            );
            self.entries.push(entry);
            return;
        }
        match guard.check(&path, false) {
            Err(e) if missing(&e) => return,
            Err(_) => {
                entry.blocked = Some(
                    text(
                        zh,
                        "已保留。路徑受保護、含連結或無法確認為本機資料夾。",
                        "Kept. Protected, linked or unverifiable local path.",
                    )
                    .into(),
                )
            }
            Ok(identity) => {
                entry.identity = Some(Arc::new(identity));
                let mut known = recognized(&path, kind);
                if kind == Kind::Local {
                    if let Some(paths) = grants(&path) {
                        known = true;
                        folders.extend(paths);
                    } else if !matches!(existing_file(&HostConfig::path(&path)), Ok(None)) {
                        self.warnings.push(text(zh, "無法安全讀取部分本機授權清單。未列出的資料夾會保留。",
                            "Some local grants could not be read safely. Unlisted folders will be kept.").into());
                    }
                }
                if !known {
                    entry.blocked = Some(
                        text(
                            zh,
                            "找不到可辨識的 Loki Omni 資料，已保留。",
                            "No recognizable Loki Omni data. Kept.",
                        )
                        .into(),
                    );
                } else if locks(&path, kind).is_err() {
                    self.host_busy |= kind == Kind::Local;
                    entry.blocked = Some(
                        text(
                            zh,
                            "資料使用中或無法鎖定。請先關閉 Loki Omni、Server 和模型服務。",
                            "In use or inaccessible. Close Loki Omni, Server and model services first.",
                        )
                        .into(),
                    );
                }
            }
        }
        self.entries.push(entry);
    }

    pub fn select(&self, ids: &[usize], confirmation: &str) -> Result<Vec<&Entry>, String> {
        let invalid = || {
            text(
                self.zh,
                "選項已變更或無法移除，請重新檢查。",
                "Selection changed or unavailable. Review it again.",
            )
            .to_owned()
        };
        let mut selected: Vec<_> = self
            .entries
            .iter()
            .filter(|e| ids.contains(&e.id))
            .collect();
        if selected.is_empty()
            || ids.len() != selected.len()
            || selected.iter().any(|e| e.blocked.is_some())
            || (selected.iter().any(|e| e.kind.external()) && confirmation != "DELETE")
        {
            return Err(invalid());
        }
        for e in &selected {
            if e.kind == Kind::Token {
                continue;
            }
            let parent = key(Path::new(&e.path));
            if self.entries.iter().any(|child| {
                child.kind != Kind::Token
                    && !ids.contains(&child.id)
                    && key(Path::new(&child.path)).starts_with(&parent)
            }) {
                return Err(text(self.zh,
                    "未刪除任何項目。選取的資料夾內還有未勾選或受保護的項目。請取消勾選上層資料夾，或逐項確認要移除的子資料夾。",
                    "Nothing was deleted. A selected folder contains an unchecked or protected item. Deselect its parent or review each nested item.").into());
            }
        }
        // Keep config.toml (the list of grants) for a retry if an external removal fails.
        selected.sort_by_key(|e| match e.kind {
            Kind::Folder => 0,
            Kind::Custom => 1,
            Kind::Local => 3,
            Kind::Token => 4,
            _ => 2,
        });
        Ok(selected)
    }
}

fn locks(path: &Path, kind: Kind) -> io::Result<Vec<File>> {
    match kind {
        Kind::Local => lock_files(path, HOST_LOCKS),
        Kind::Models => lock_files(path, HELPER_LOCKS),
        Kind::Custom => {
            let mut locks = lock_files(path, HOST_LOCKS)?;
            locks.extend(lock_files(path, HELPER_LOCKS)?);
            Ok(locks)
        }
        _ => Ok(vec![]),
    }
}

impl Entry {
    fn verify(&self, guard: &Guard) -> io::Result<()> {
        let actual = guard.check(Path::new(&self.path), self.kind.external())?;
        if Some(&actual) != self.identity.as_deref() {
            return Err(io::ErrorKind::InvalidData.into());
        }
        Ok(())
    }
}

pub struct Prepared<'a> {
    roots: Vec<(&'a Entry, Vec<File>)>,
    _locks: Vec<File>,
    forget_token: bool,
}

pub fn prepare<'a>(
    guard: &Guard,
    selected: &[&'a Entry],
    zh: bool,
) -> Result<Prepared<'a>, String> {
    // Preflight the complete selection before the first irreversible operation.
    // If both a parent and child were independently approved, remove them once.
    let dirs: Vec<_> = selected
        .iter()
        .copied()
        .filter(|e| e.kind != Kind::Token)
        .collect();
    let mut held = Vec::new();
    let mut roots = Vec::new();
    for entry in &dirs {
        let path = Path::new(&entry.path);
        let error = |e: io::Error| {
            let reason = if e.kind() == io::ErrorKind::InvalidInput {
                text(
                    zh,
                    "資料夾內有連結、接合點或不安全的路徑。未刪除任何項目。",
                    "A link, junction or unsafe path was found. Nothing was deleted.",
                )
            } else {
                text(
                    zh,
                    "無法確認資料夾可安全移除。未刪除任何項目。",
                    "Could not verify this folder. Nothing was deleted.",
                )
            };
            format!("{reason}\n{}\n{e}", entry.path)
        };
        entry.verify(guard).map_err(error)?;
        held.extend(locks(path, entry.kind).map_err(error)?);
        if dirs.iter().any(|parent| {
            parent.id != entry.id && key(path).starts_with(key(Path::new(&parent.path)))
        }) {
            continue;
        }
        let pins = paths::pin_parents(path).map_err(error)?;
        paths::check_tree(path).map_err(error)?;
        roots.push((*entry, pins));
    }
    Ok(Prepared {
        roots,
        _locks: held,
        forget_token: selected.iter().any(|e| e.kind == Kind::Token),
    })
}

impl Prepared<'_> {
    pub fn remove(self, guard: &Guard) -> Result<(), String> {
        for (entry, _pins) in self.roots {
            entry
                .verify(guard)
                .and_then(|()| fs::remove_dir_all(&entry.path))
                .map_err(|e| format!("{}\n{e}", entry.path))?;
        }
        if self.forget_token {
            crate::prefs::forget_token().map_err(|e| format!("Windows Credential Manager\n{e}"))?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Manifest {
        let entries = [
            (Kind::Local, r"C:\AppData\Loki Omni"),
            (Kind::Folder, r"F:\Games"),
            (Kind::Folder, r"f:\games\Saves"),
            (Kind::Custom, r"F:\My Loki Omni"),
            (Kind::Web, r"C:\AppData\com.icercat.loki.omni"),
        ]
        .into_iter()
        .enumerate()
        .map(|(id, (kind, path))| Entry {
            id,
            kind,
            path: path.to_owned(),
            blocked: None,
            identity: None,
        })
        .collect();
        Manifest {
            zh: true,
            entries,
            warnings: vec![],
            host_busy: false,
        }
    }

    #[test]
    fn only_explicit_available_entries_can_be_selected() {
        let mut manifest = sample();
        manifest.entries[4].blocked = Some("in use".into());
        for invalid in [&[][..], &[0, 0], &[0, 4], &[10]] {
            assert!(manifest.select(invalid, "DELETE").is_err());
        }
        assert!(manifest.select(&[0], "").is_ok());
        for external in [2, 3] {
            for wrong in ["", "delete", "DELETE "] {
                assert!(manifest.select(&[0, external], wrong).is_err());
            }
            assert!(manifest.select(&[external], "DELETE").is_ok());
        }
    }

    #[test]
    fn no_implicit_selection_of_a_nested_folder() {
        let mut manifest = sample();
        assert!(manifest.select(&[1], "DELETE").is_err());
        assert!(manifest.select(&[2], "DELETE").is_ok());
        let all = manifest.select(&[0, 1, 2], "DELETE").unwrap();
        assert_eq!(all.last().unwrap().kind, Kind::Local);
        manifest.entries[2].blocked = Some("protected".into());
        assert!(manifest.select(&[1, 2], "DELETE").is_err());
        assert!(manifest.select(&[1], "DELETE").is_err());
    }

    #[test]
    fn reads_only_local_file_and_command_grants_without_creating_settings() {
        let tmp = tempfile::tempdir().unwrap();
        let path = HostConfig::path(tmp.path());
        assert!(grants(tmp.path()).is_none());
        assert!(!path.exists());
        let mut config = HostConfig::load(tmp.path()).unwrap();
        config.tools.folders = vec![r"F:\files".into()];
        config.commands.folders = vec![r"F:\commands".into()];
        fs::write(&path, toml::to_string(&config).unwrap()).unwrap();
        assert_eq!(
            grants(tmp.path()).unwrap(),
            [PathBuf::from(r"F:\files"), PathBuf::from(r"F:\commands")]
        );
        fs::write(path, b"invalid config").unwrap();
        assert!(grants(tmp.path()).is_none());
    }

    #[test]
    fn live_host_or_download_blocks_removal_and_probing_creates_no_lock() {
        let tmp = tempfile::tempdir().unwrap();
        for (kind, lock) in [
            (Kind::Local, "server.lock"),
            (Kind::Local, "loki.lock"),
            (Kind::Local, "tray.lock"),
            (Kind::Models, "voice.lock"),
        ] {
            let file = tmp.path().join(lock);
            assert!(locks(tmp.path(), kind).is_ok());
            assert!(!file.exists());
            let active = File::create(&file).unwrap();
            active.try_lock().unwrap();
            assert!(locks(tmp.path(), kind).is_err());
            drop(active);
            assert!(locks(tmp.path(), kind).is_ok());
        }
    }

    // Windows runners can give TEMP a short name or a verbatim prefix.
    // Resolve only the trusted fixture parent before creating the test folders.
    fn local_fixture() -> tempfile::TempDir {
        let parent = env::temp_dir().canonicalize().unwrap();
        let path = parent.to_str().unwrap();
        tempfile::tempdir_in(path.strip_prefix(r"\\?\").unwrap_or(path)).unwrap()
    }

    #[test]
    fn grants_and_overrides_cannot_remove_shared_data_even_with_confirmation() {
        let tmp = local_fixture();
        let guard = Guard::new("ABCDEFGHIJKLMNOPQRSTUVWXYZ".into(), tmp.path()).unwrap();
        let mut list = sample();
        for (kind, name) in [
            (Kind::Folder, "Loki"),
            (Kind::Custom, "Loki Qwen"),
            (Kind::Custom, "helpers"),
        ] {
            let path = tmp.path().join(name);
            fs::create_dir(&path).unwrap();
            let id = list.entries.len();
            list.add(&guard, path, kind, &mut vec![]);
            assert!(list.entries[id].identity.is_none());
            assert!(list.select(&[id], "DELETE").is_err());
        }
    }

    #[test]
    fn removal_only_touches_the_selected_temporary_folder() {
        let tmp = local_fixture();
        let guard = Guard::new("ABCDEFGHIJKLMNOPQRSTUVWXYZ".into(), tmp.path()).unwrap();
        let mut list = Manifest {
            zh: false,
            entries: vec![],
            warnings: vec![],
            host_busy: false,
        };
        for name in ["keep", "selected"] {
            let path = tmp.path().join(name);
            fs::create_dir(&path).unwrap();
            fs::write(path.join("sample"), b"fixture").unwrap();
            list.add(&guard, path, Kind::Web, &mut vec![]);
        }
        let selected = list.select(&[1], "").unwrap();
        let prepared = prepare(&guard, &selected, false).unwrap();
        prepared.remove(&guard).unwrap();
        drop(list);
        assert!(tmp.path().join("keep/sample").is_file());
        assert!(!tmp.path().join("selected").exists());
    }

    #[test]
    fn a_replaced_folder_stops_the_whole_batch_before_the_first_removal() {
        let tmp = local_fixture();
        let guard = Guard::new("ABCDEFGHIJKLMNOPQRSTUVWXYZ".into(), tmp.path()).unwrap();
        let mut list = Manifest {
            zh: false,
            entries: vec![],
            warnings: vec![],
            host_busy: false,
        };
        let first = tmp.path().join("first");
        let second = tmp.path().join("second");
        for path in [&first, &second] {
            fs::create_dir(path).unwrap();
            list.add(&guard, path.clone(), Kind::Web, &mut vec![]);
        }
        let selected = list.select(&[0, 1], "").unwrap();
        fs::rename(&second, tmp.path().join("old")).unwrap();
        fs::create_dir(&second).unwrap();
        assert!(prepare(&guard, &selected, false).is_err());
        assert!(first.is_dir() && second.is_dir());
    }
}
