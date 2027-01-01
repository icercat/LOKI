//! Runs before WebView initialization, the single instance plugin, or a host.
//! No IPC, remote setting, chat tool or unattended action can request recovery.
use super::{Installer, Policy, Updater, windows};
use crate::Shell;
use loki_helpers::update;
use rfd::{MessageButtons, MessageDialog, MessageDialogResult, MessageLevel};
use serde::Serialize;
use std::{
    fs::{self, File},
    io::Read,
    path::Path,
    time::Duration,
};
use tauri::{AppHandle, Manager};
use winreg::{
    RegKey,
    enums::{HKEY_CURRENT_USER, KEY_READ, KEY_SET_VALUE},
};

const CURRENT: &str = env!("CARGO_PKG_VERSION");
const START_MENU: &str = "請先結束 Loki，再從 Windows 開始選單開啟「Loki 更新復原」。";

#[derive(Clone, PartialEq, Eq, Serialize)]
pub(super) struct Report {
    previous: String,
    note: &'static str,
    healthy: bool,
}

fn registry() -> std::io::Result<RegKey> {
    RegKey::predef(HKEY_CURRENT_USER).open_subkey_with_flags(windows::KEY, KEY_READ | KEY_SET_VALUE)
}

pub(super) fn read() -> Option<Report> {
    let key = registry().ok()?;
    let previous: String = key.get_value("LokiPrevious").ok()?;
    if previous.len() > 32 || !previous.starts_with("0.3.") || previous[4..].parse::<u32>().is_err()
    {
        return None;
    }
    let health = key.get_value::<String, _>("LokiHealth").unwrap_or_default();
    Some(Report {
        previous,
        healthy: health == "ok",
        note: match health.as_str() {
            "ok" => "啟動檢查已通過。",
            "host" => "內建主機沒有通過本機健康檢查。請先檢查設定、資料庫和通訊埠。",
            "startup" => "桌面程式無法啟動。請先確認 WebView2 可正常使用。",
            "timeout" => "更新後 90 秒內沒有收到桌面與主機的就緒訊號。",
            _ => "尚未確認更新後的首次啟動。",
        },
    })
}

fn record(status: &str) {
    if windows::installed()
        && let Ok(key) = registry()
    {
        if status == "ok" {
            let _ = key.set_value("LokiLastGood", &CURRENT);
        }
        let _ = key.set_value("LokiHealth", &status);
    }
}

pub(crate) fn startup_failed() {
    if windows::installed() && read().is_some() {
        record("startup");
    }
}

async fn healthy(port: u16) -> bool {
    let Ok(client) = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(2))
        .build()
    else {
        return false;
    };
    let url = format!("http://127.0.0.1:{port}/health");
    let Ok(response) = client.get(url).send().await else {
        return false;
    };
    response.status() == reqwest::StatusCode::OK
        && response.text().await.is_ok_and(|text| text == "ok")
}

/// A main webview heartbeat proves that the frontend mounted. Only probe
/// the local loopback port. A remote host being offline is not a bad update.
pub(super) fn check_startup(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        let shell = app.state::<tokio::sync::Mutex<Shell>>();
        let probe = async {
            loop {
                let port = shell.lock().await.health_port();
                match port {
                    Ok(None) => return true,
                    Ok(Some(port)) if healthy(port).await => return true,
                    _ => tokio::time::sleep(Duration::from_secs(1)).await,
                }
            }
        };
        let success = tokio::time::timeout(Duration::from_secs(30), probe)
            .await
            .unwrap_or(false);
        record(if success { "ok" } else { "host" });
        let updater = app.state::<Updater>();
        let mut state = updater.lock();
        state.recovery = read();
        updater.publish(&app, &state);
    });
}

fn warning(message: &str) {
    MessageDialog::new()
        .set_level(MessageLevel::Warning)
        .set_title("Loki 更新復原")
        .set_description(message)
        .show();
}

fn describe(report: &Report) -> String {
    format!(
        "Loki v{CURRENT}　上次可用版本 v{}\n{}",
        report.previous, report.note
    )
}

/// A separate native process launched by /UPDATE /R can report a hang or a
/// crash before setup(), without a WebView and without installing anything.
fn watch() {
    for _ in 0..90 {
        if !windows::installed() {
            return;
        }
        let Some(report) = read() else { return };
        if report.healthy {
            return;
        }
        if registry()
            .and_then(|key| key.get_value::<String, _>("LokiHealth"))
            .is_ok_and(|s| s != "pending")
        {
            warning(&format!("{}\n{START_MENU}", describe(&report)));
            return;
        }
        std::thread::sleep(Duration::from_secs(1));
    }
    if let Some(report) = read()
        && !report.healthy
    {
        record("timeout");
        if let Some(report) = read() {
            warning(&format!("{}\n{START_MENU}", describe(&report)));
        }
    }
}

fn eligible(dir: &Path, previous: &str) -> Result<update::Release, String> {
    let release = update::previous_desktop()?;
    // Only a reviewed storage format may be restored. Do not infer schema
    // support from SemVer or from the database currently on disk.
    if previous != release.version || previous != "0.3.25" {
        return Err("沒有與上次可用版本相符的已驗證復原套件。".into());
    }
    if !loki_server::HostConfig::compatible_for_recovery(dir, 4) {
        return Err(
            "無法確認資料庫與舊版相容，已禁止復原。請保留資料並檢查 SQLite 或外部資料庫設定。"
                .into(),
        );
    }
    Ok(release)
}

fn package(release: &update::Release) -> Result<Vec<u8>, String> {
    // A downloaded installer can be reused offline. Only read the signed
    // file name, bound its size, then stage verified bytes in a private temp.
    if let Some(path) = dirs::download_dir().map(|dir| dir.join(&release.name))
        && path
            .symlink_metadata()
            .is_ok_and(|m| m.is_file() && m.len() == release.size)
    {
        let mut bytes = Vec::new();
        File::open(path)
            .and_then(|f| f.take(release.size + 1).read_to_end(&mut bytes))
            .map_err(|_| "無法讀取下載資料夾中的舊版安裝檔")?;
        update::verify_bytes(release, &bytes)?;
        return Ok(bytes);
    }
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|_| "無法啟動復原下載")?
        .block_on(update::download_previous_desktop())
}

fn restore(dir: &Path, report: &Report) -> Result<(), String> {
    if let Some(reason) = windows::process_blocker(true) {
        return Err(reason.into());
    }
    let release = eligible(dir, &report.previous)?;
    let confirmed = MessageDialog::new()
        .set_level(MessageLevel::Warning)
        .set_title("確認復原 Loki")
        .set_description(format!("{}\n\n資料庫相容。確定回復至 v{} 並重新啟動嗎？\n保留資料並關閉自動更新，避免重複安裝。優先驗證下載資料夾中的安裝檔，沒有時從 GitHub 下載。", describe(report), report.previous))
        .set_buttons(MessageButtons::YesNo)
        .show();
    if confirmed != MessageDialogResult::Yes {
        return Ok(());
    }
    let installer = Installer::stage(&release, package(&release)?)?;
    if !windows::installed() || read().as_ref() != Some(report) {
        return Err("安裝狀態已變更，請重新檢查。".into());
    }
    if let Some(reason) = windows::process_blocker(true) {
        return Err(reason.into());
    }
    let lock = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(dir.join("loki.lock"))
        .map_err(|_| "無法確認本機資料狀態")?;
    lock.try_lock()
        .map_err(|_| "主機仍在使用資料庫，請先關閉主機")?;
    eligible(dir, &report.previous)?;
    let policy = Policy::load(dir);
    Policy {
        automatic: false,
        ..policy
    }
    .save(dir)
    .map_err(|_| "無法安全暫停自動更新")?;
    if let Err(problem) = installer.recover() {
        let _ = policy.save(dir);
        return Err(format!("無法啟動復原安裝檔。{problem}"));
    }
    Ok(())
}

pub(crate) fn run() -> Option<i32> {
    let mut args = std::env::args_os().skip(1);
    let command = args.next()?;
    let action = command.to_str()?;
    if !matches!(
        action,
        "--watch-update" | "--recover-update" | "--recovery-status"
    ) {
        return None;
    }
    if args.next().is_some() || !windows::installed() {
        return Some(1);
    }
    if action == "--watch-update" {
        watch();
        return Some(0);
    }
    let Some(dir) = std::env::var_os(crate::DATA_DIR_ENV)
        .map(std::path::PathBuf::from)
        .or_else(loki_server::default_data_dir)
    else {
        return Some(1);
    };
    let Some(report) = read() else {
        if action == "--recover-update" {
            warning("找不到這次更新前的可用版本，已保留現有安裝。");
        }
        return Some(1);
    };
    if action == "--recovery-status" {
        let compatible = eligible(&dir, &report.previous).is_ok();
        println!(
            "{}",
            serde_json::json!({"version":CURRENT,"startup":report,"compatible":compatible})
        );
        return Some(i32::from(!compatible));
    }
    if let Err(problem) = restore(&dir, &report) {
        warning(&format!("{}\n\n{problem}", describe(&report)));
        return Some(1);
    }
    Some(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_reviewed_baseline_can_be_restored() {
        let root = tempfile::tempdir().unwrap();
        let package = eligible(root.path(), "0.3.25").unwrap();
        assert_eq!(package.name, "Loki_0.3.25_x64-setup.exe");
        assert!(eligible(root.path(), CURRENT).is_err());
        assert!(eligible(root.path(), "0.3.24").is_err());
    }
}
