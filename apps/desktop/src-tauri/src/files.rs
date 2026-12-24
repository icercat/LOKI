//! The form for files, translated to and from two fields of the host's
//! `[tools]` table.

use std::path::{Path, PathBuf};

use loki_providers::ToolsConfig;
use loki_server::HostConfig;
use serde::{Deserialize, Serialize};
use tokio::sync::Mutex;
use toml::Table;

use crate::shell::{Session, Shell};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileSettings {
    pub folders: Vec<String>,
    /// Whether Loki may ask to change files in them.
    pub write: bool,
}

pub fn describe(config: &ToolsConfig) -> FileSettings {
    FileSettings {
        folders: config
            .folders
            .iter()
            .map(|folder| folder.display().to_string())
            .collect(),
        write: config.write,
    }
}

/// Everything else in the table stays as it is.
pub fn changed(
    config: ToolsConfig,
    change: &FileSettings,
    data_dir: &Path,
) -> Result<ToolsConfig, String> {
    let own = data_dir.canonicalize().map_err(|error| error.to_string())?;
    let mut folders: Vec<PathBuf> = Vec::new();
    for folder in &change.folders {
        let folder = PathBuf::from(folder);
        // One on a disk that is away stays in the list until it is back.
        let real = folder.canonicalize().unwrap_or_else(|_| folder.clone());
        if real.starts_with(&own) || own.starts_with(&real) {
            return Err("這個資料夾裡有 Loki 自己的資料，請選別的資料夾".into());
        }
        if !folders.contains(&folder) {
            folders.push(folder);
        }
    }
    Ok(ToolsConfig {
        folders,
        write: change.write,
        ..config
    })
}

pub async fn apply(shell: &Mutex<Shell>, change: FileSettings) -> Result<Session, String> {
    let failed = |error: &dyn std::fmt::Display| format!("無法儲存設定：{error}");
    let mut shell = shell.lock().await;
    let config = HostConfig::load(&shell.data_dir).map_err(|error| failed(&error))?;
    let tools = changed(config.tools, &change, &shell.data_dir)?;
    let table = Table::try_from(tools).map_err(|error| failed(&error))?;
    HostConfig::replace_table(&shell.data_dir, "tools", &table).map_err(|error| failed(&error))?;
    shell.stop_host().await;
    Ok(shell.session().await)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_folders_and_the_switch_change() {
        let data = tempfile::tempdir().unwrap();
        let notes = tempfile::tempdir().unwrap();
        let path = notes.path().display().to_string();
        let change = FileSettings {
            folders: vec![path.clone(), path.clone(), "/away/disk".into()],
            write: true,
        };
        let before = ToolsConfig {
            web: false,
            ..ToolsConfig::default()
        };
        let config = changed(before, &change, data.path()).unwrap();
        assert!(config.enabled && !config.web && config.write);
        assert_eq!(describe(&config).folders, [path, "/away/disk".into()]);
    }

    #[test]
    fn lokis_own_data_is_never_opened() {
        let data = tempfile::tempdir().unwrap();
        let inside = data.path().join("themes");
        std::fs::create_dir(&inside).unwrap();
        for folder in [data.path(), &inside, data.path().parent().unwrap()] {
            let change = FileSettings {
                folders: vec![folder.display().to_string()],
                write: false,
            };
            let refused = changed(ToolsConfig::default(), &change, data.path());
            assert!(refused.is_err(), "{}", folder.display());
        }
    }
    #[tokio::test]
    async fn a_lost_folder_stops_nothing() {
        let data = tempfile::tempdir().unwrap();
        let shell = Mutex::new(Shell::new(data.path().to_owned()));
        shell.lock().await.session().await;
        let path = HostConfig::path(data.path());
        let text = std::fs::read_to_string(&path).unwrap();
        std::fs::write(&path, text.replace("web = true", "web = false")).unwrap();

        let change = FileSettings {
            folders: vec!["/away/disk".into()],
            write: true,
        };
        let session = apply(&shell, change.clone()).await.unwrap();
        let session = serde_json::to_value(session).unwrap();
        assert_eq!(session["error"], serde_json::Value::Null);
        let tools = HostConfig::load(data.path()).unwrap().tools;
        assert_eq!(describe(&tools), change);
        assert!(!tools.web, "the other fields stay");
        shell.lock().await.stop_host().await;
    }
}
