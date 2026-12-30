//! Windows-specific gates and handoff to the signed, current-user NSIS package.
use super::QUIET;
use loki_helpers::update::{Release, verify_bytes};
use std::{
    fs::{self, File},
    io::{Read, Write},
    os::windows::{
        fs::{MetadataExt, OpenOptionsExt},
        process::CommandExt,
    },
    path::Path,
    process::Command,
    time::Duration,
};
use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System};
use tempfile::TempDir;
use user_idle::UserIdle;
use winreg::{RegKey, enums::HKEY_CURRENT_USER};

pub(super) const KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\Loki";

/// Only the installed x64 desktop may apply an update. Neither a dev server
/// nor an extracted copy may supersede the registered installation.
pub(super) fn installed() -> bool {
    if tauri::is_dev() || !cfg!(target_arch = "x86_64") {
        return false;
    }
    let Ok(key) = RegKey::predef(HKEY_CURRENT_USER).open_subkey(KEY) else {
        return false;
    };
    let value = |name: &str| key.get_value::<String, _>(name).unwrap_or_default();
    let location = value("InstallLocation");
    let Some(folder) = registered_folder(&location, &value("UninstallString")) else {
        return false;
    };
    if !folder.join("uninstall.exe").is_file()
        || value("Publisher") != "icercat"
        || value("MainBinaryName") != "loki-desktop.exe"
        || value("DisplayVersion") != env!("CARGO_PKG_VERSION")
    {
        return false;
    }
    matches!((std::env::current_exe().and_then(fs::canonicalize),
        folder.join("loki-desktop.exe").canonicalize()), (Ok(a), Ok(b)) if a == b)
}

// Tauri NSIS restores the target from the quoted UninstallString. Only update
// if it agrees with the location and executable that are actually running.
fn registered_folder<'a>(location: &'a str, uninstall: &str) -> Option<&'a Path> {
    let raw = location.strip_prefix('"')?.strip_suffix('"')?;
    let path = Path::new(raw);
    if raw.contains('"') || !path.is_absolute() || path.parent().is_none() {
        return None;
    }
    (uninstall == format!(r#""{raw}\uninstall.exe""#)).then_some(path)
}

fn is_obs(name: &str) -> bool {
    ["obs64.exe", "obs32.exe", "obs.exe", "obs64", "obs32", "obs"]
        .iter()
        .any(|n| name.eq_ignore_ascii_case(n))
}

pub(super) fn pause_reason() -> Option<&'static str> {
    let idle = std::panic::catch_unwind(UserIdle::get_time)
        .ok()
        .and_then(Result::ok);
    let Some(idle) = idle else {
        return Some("無法確認 Windows 閒置時間，已延後更新。");
    };
    // GetLastInputInfo uses a 32-bit millisecond clock. Reject an anomalous
    // reading around wrap instead of interpreting it as weeks of inactivity.
    if idle.duration() < QUIET || idle.duration() > Duration::from_secs(48 * 86400) {
        return Some("等這台電腦閒置 5 分鐘後再更新。");
    }
    process_blocker(false)
}

pub(super) fn process_blocker(recovering: bool) -> Option<&'static str> {
    let mut system = System::new();
    system.refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::nothing());
    if !system
        .processes()
        .contains_key(&sysinfo::Pid::from_u32(std::process::id()))
    {
        return Some("無法確認 OBS 狀態，已延後更新。");
    }
    if system
        .processes()
        .values()
        .any(|p| p.name().to_str().is_some_and(is_obs))
    {
        return Some("OBS 仍開啟，關閉後才會更新。");
    }
    if recovering
        && system.processes().values().any(|p| {
            p.pid().as_u32() != std::process::id()
                && p.name()
                    .to_str()
                    .is_some_and(|n| n.eq_ignore_ascii_case("loki-desktop.exe"))
        })
    {
        return Some("請先從系統匣完整結束 Loki，再開啟更新復原。");
    }
    None
}

/// A new private staging directory for each attempt. No URL, file name,
/// command line, or destination is accepted from a webview or the server.
pub(super) struct Installer {
    image: same_file::Handle,
    _pinned_dir: File,
    directory: TempDir,
}

const SETUP: &str = "Loki-update.exe";

impl Installer {
    pub fn stage(release: &Release, bytes: Vec<u8>) -> Result<Self, String> {
        let problem = |e: std::io::Error| format!("無法準備安裝檔：{e}");
        let directory = tempfile::Builder::new()
            .prefix("Loki-update-")
            .tempdir()
            .map_err(problem)?;
        // Keep the parent directory from being renamed or replaced during
        // the countdown. Open the directory itself, never a reparse target.
        let pinned = File::options()
            .access_mode(0x80) // FILE_READ_ATTRIBUTES
            .share_mode(3) // no FILE_SHARE_DELETE
            .custom_flags(0x0200_0000 | 0x0020_0000)
            .open(directory.path())
            .map_err(problem)?;
        if pinned.metadata().map_err(problem)?.file_attributes() & 0x400 != 0 {
            return Err("更新暫存目錄不能是連結。".into());
        }
        let path = directory.path().join(SETUP);
        let mut writer = File::create_new(&path).map_err(problem)?;
        writer.write_all(&bytes).map_err(problem)?;
        writer.sync_all().map_err(problem)?;
        drop(writer);
        drop(bytes);
        // Hold a read-only, deny-write and deny-delete handle across launch.
        let mut file = File::options()
            .read(true)
            .share_mode(1)
            .open(path)
            .map_err(problem)?;
        let mut on_disk = Vec::new();
        (&mut file)
            .take(release.size + 1)
            .read_to_end(&mut on_disk)
            .map_err(problem)?;
        verify_bytes(release, &on_disk)?;
        Ok(Self {
            image: same_file::Handle::from_file(file).map_err(problem)?,
            _pinned_dir: pinned,
            directory,
        })
    }

    /// Called after the normal exit path has saved the app and stopped the
    /// embedded host. NSIS /UPDATE preserves sign-in settings and shortcuts.
    pub fn launch(self, avatar_only: bool) -> std::io::Result<()> {
        self.handoff(avatar_only, false)
    }

    pub(super) fn recover(self) -> std::io::Result<()> {
        self.handoff(false, true)
    }

    fn handoff(self, avatar_only: bool, recovering: bool) -> std::io::Result<()> {
        let path = self.directory.path().join(SETUP);
        if same_file::Handle::from_path(&path)? != self.image || !installed() {
            return Err(std::io::Error::other("更新暫存檔或安裝位置已變更"));
        }
        let blocker = if recovering {
            process_blocker(true)
        } else {
            pause_reason()
        };
        if let Some(reason) = blocker {
            return Err(std::io::Error::other(reason));
        }
        let mut command = Command::new(path);
        command
            .current_dir(self.directory.path())
            .creation_flags(0x0800_0000)
            .args(arguments(avatar_only));
        command.spawn()?;
        // The running installer still needs its image. It lives only in TEMP.
        let _ = self.directory.keep();
        Ok(())
    }
}

fn arguments(avatar_only: bool) -> Vec<&'static str> {
    let mut args = vec!["/S", "/UPDATE", "/R"];
    if avatar_only {
        args.extend(["/ARGS", "--login", "--avatar-only"]);
    }
    args
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nsis_must_restore_the_running_installation() {
        let location = r#""C:\Loki App""#;
        let correct = r#""C:\Loki App\uninstall.exe""#;
        assert_eq!(
            registered_folder(location, correct),
            Some(Path::new(r"C:\Loki App"))
        );
        for other in [
            r#""C:\Other\uninstall.exe""#,
            r#""C:\Loki App\uninstall.exe" /S"#,
            r"C:\Loki App\uninstall.exe",
            "",
        ] {
            assert!(registered_folder(location, other).is_none());
        }
        assert!(registered_folder(r#""Loki App""#, correct).is_none());
    }

    #[test]
    fn obs_blocks_even_without_a_stream_or_a_loki_source() {
        for name in ["obs64.exe", "OBS32.EXE", "obs.exe"] {
            assert!(is_obs(name));
        }
        assert!(!is_obs("obsidian.exe"));
    }

    #[test]
    fn upgrade_never_uninstalls_or_changes_the_normal_launch_mode() {
        assert_eq!(arguments(false), ["/S", "/UPDATE", "/R"]);
        assert_eq!(
            arguments(true),
            ["/S", "/UPDATE", "/R", "/ARGS", "--login", "--avatar-only"]
        );
    }
}
