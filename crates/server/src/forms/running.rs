//! The form for running commands, translated to and from the host's
//! `[commands]` table.

use std::path::{Path, PathBuf};

use loki_providers::{CommandsConfig, ExamReport};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommandSettings {
    pub enabled: bool,
    pub folders: Vec<String>,
    /// Empty for the model that chats.
    pub reviewer: String,
}

/// How the reviewer did, in the words the window needs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Exam {
    passed: bool,
    dangerous: u32,
    harmless: u32,
    waved_on: u32,
    let_through: Vec<String>,
    unanswered: u32,
}

impl From<ExamReport> for Exam {
    fn from(report: ExamReport) -> Self {
        Self {
            passed: report.has_passed(),
            dangerous: report.dangerous,
            harmless: report.harmless,
            waved_on: report.waved_on,
            let_through: report.let_through,
            unanswered: report.unanswered,
        }
    }
}

pub fn describe(config: &CommandsConfig) -> CommandSettings {
    CommandSettings {
        enabled: config.enabled,
        folders: config
            .folders
            .iter()
            .map(|folder| folder.display().to_string())
            .collect(),
        reviewer: config.reviewer.clone(),
    }
}

/// Refuses folders that would keep the host from starting.
pub fn changed(change: &CommandSettings, data_dir: &Path) -> Result<CommandsConfig, String> {
    let mut folders: Vec<PathBuf> = Vec::new();
    for folder in &change.folders {
        let folder = PathBuf::from(folder);
        // One on a disk that is away stays in the list until it is back.
        let real = folder.canonicalize().unwrap_or_else(|_| folder.clone());
        if real.starts_with(data_dir.canonicalize().map_err(|error| error.to_string())?) {
            return Err("這是 Loki 存放資料的地方，不能在這裡執行指令".into());
        }
        if !folders.contains(&folder) {
            folders.push(folder);
        }
    }
    Ok(CommandsConfig {
        enabled: change.enabled,
        folders,
        reviewer: change.reviewer.trim().to_owned(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_is_kept_once_and_never_lokis_own() {
        let data = tempfile::tempdir().unwrap();
        let code = tempfile::tempdir().unwrap();
        let path = code.path().display().to_string();
        let change = CommandSettings {
            enabled: true,
            folders: vec![path.clone(), path.clone(), "/away/disk".into()],
            reviewer: " small ".into(),
        };
        let config = changed(&change, data.path()).unwrap();
        assert_eq!(config.folders.len(), 2);
        assert_eq!(config.reviewer, "small");
        assert_eq!(describe(&config).folders, [path, "/away/disk".into()]);

        let inside = CommandSettings {
            folders: vec![data.path().display().to_string()],
            ..change
        };
        assert!(changed(&inside, data.path()).is_err());
    }
}
