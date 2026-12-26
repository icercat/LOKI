//! Opt-in is bound to one paired host and device. Only the two active,
//! user-authored prompt files leave the desktop, and only for a changed revision.
use loki_server::prompts::PromptDocs;
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::ErrorKind,
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};
use tauri::{State, WebviewWindow};
use tokio::sync::Mutex;

use crate::shell::Shell;

const FILE: &str = "prompt-sync.json";
const READ_ERROR: &str = "無法讀取上次同步記錄，請檢查 prompt-sync.json";
const WRITE_ERROR: &str = "無法儲存本機同步記錄";

#[derive(Default, Deserialize, Serialize)]
#[serde(default)]
struct Binding {
    host: String,
    device: String,
    enabled: bool,
    base: Option<String>,
    backup: Option<String>,
    updated_at: Option<u64>,
}

impl Binding {
    fn load(folder: &Path, host: &str, device: &str) -> Result<Self, String> {
        let path = folder.join(FILE);
        let saved = match fs::symlink_metadata(&path) {
            Err(error) if error.kind() == ErrorKind::NotFound => Self::default(),
            Ok(meta) if meta.is_file() && meta.len() <= 16_384 => {
                serde_json::from_slice(&fs::read(path).map_err(|_| READ_ERROR)?)
                    .map_err(|_| READ_ERROR)?
            }
            _ => return Err(READ_ERROR.into()),
        };
        if saved.host == host && saved.device == device {
            if saved.base.as_deref().is_some_and(|v| !valid_revision(v)) {
                return Err(READ_ERROR.into());
            }
            Ok(saved)
        } else {
            Ok(Self {
                host: host.into(),
                device: device.into(),
                ..Self::default()
            })
        }
    }

    fn save(&self, folder: &Path) -> Result<(), String> {
        let mut temp = tempfile::NamedTempFile::new_in(folder).map_err(|_| WRITE_ERROR)?;
        serde_json::to_writer(&mut temp, self).map_err(|_| WRITE_ERROR)?;
        temp.as_file().sync_all().map_err(|_| WRITE_ERROR)?;
        temp.persist(folder.join(FILE)).map_err(|_| WRITE_ERROR)?;
        Ok(())
    }
}

fn valid_revision(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Profile {
    enabled: bool,
    base: Option<String>,
    backup: Option<String>,
    updated_at: Option<u64>,
    revision: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    docs: Option<PromptDocs>,
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Change {
    Inspect,
    Enable,
    Disable,
    Documents {
        revision: String,
    },
    Commit {
        revision: String,
        backup: Option<String>,
    },
}

#[tauri::command]
pub(crate) async fn prompt_profile(
    window: WebviewWindow,
    shell: State<'_, Mutex<Shell>>,
    host: String,
    device: String,
    change: Change,
) -> Result<Profile, String> {
    let main = window.label() == "main";
    if !main
        && (window.label() != crate::quick::LABEL
            || matches!(change, Change::Enable | Change::Disable))
    {
        return Err("請從主視窗設定同步".into());
    }
    let shell = shell.lock().await;
    if host.is_empty() || host != shell.seeing_host() || device.is_empty() || device.len() > 128 {
        return Err("主機或裝置已變更，請重新確認".into());
    }
    profile(&shell.data_dir, &host, &device, change, || {
        shell.prompt_documents()
    })
}

fn profile(
    folder: &Path,
    host: &str,
    device: &str,
    change: Change,
    source: impl FnOnce() -> Result<PromptDocs, String>,
) -> Result<Profile, String> {
    let mut saved = Binding::load(folder, host, device)?;
    let mut docs = None;
    let mut revision = None;
    match change {
        Change::Enable | Change::Disable => {
            saved.enabled = matches!(change, Change::Enable);
            saved.save(folder)?;
        }
        Change::Commit { revision, backup } => {
            if !saved.enabled || !valid_revision(&revision) {
                return Err("同步設定已變更".into());
            }
            if let Some(id) = backup {
                if id.is_empty()
                    || id.len() > 120
                    || !id
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
                {
                    return Err("伺服器備份識別碼不正確".into());
                }
                saved.backup = Some(id);
            }
            saved.base = Some(revision);
            saved.updated_at = Some(
                SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_millis() as u64,
            );
            saved.save(folder)?;
        }
        Change::Inspect | Change::Documents { .. } if saved.enabled => {
            let local = source()?;
            let hash = local.revision();
            if let Change::Documents { revision: expected } = change {
                if expected != hash {
                    return Err("本機內容已變更，請再試一次".into());
                }
                docs = Some(local);
            }
            revision = Some(hash);
        }
        _ => {}
    }
    Ok(Profile {
        enabled: saved.enabled,
        base: saved.base,
        backup: saved.backup,
        updated_at: saved.updated_at,
        revision,
        docs,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_enabled_pair_can_read_documents_and_only_at_the_checked_revision() {
        let dir = tempfile::tempdir().unwrap();
        let call = |host: &str, device: &str, change| {
            profile(dir.path(), host, device, change, || {
                Ok(PromptDocs {
                    personality: "test character".into(),
                    system_prompt: "extra instructions".into(),
                })
            })
        };
        let inspect = || call("ws://one", "a", Change::Inspect).unwrap();
        assert!(!inspect().enabled);
        call("ws://one", "a", Change::Enable).unwrap();
        let local = inspect();
        assert!(local.docs.is_none());
        let revision = local.revision.unwrap();
        let fetch = || Change::Documents {
            revision: revision.clone(),
        };
        assert!(call("ws://two", "a", fetch()).unwrap().docs.is_none());
        assert!(call("ws://one", "b", fetch()).unwrap().docs.is_none());
        assert!(
            call(
                "ws://one",
                "a",
                Change::Documents {
                    revision: "stale".into()
                }
            )
            .is_err()
        );
        assert_eq!(
            call("ws://one", "a", fetch())
                .unwrap()
                .docs
                .unwrap()
                .personality,
            "test character"
        );
        call(
            "ws://one",
            "a",
            Change::Commit {
                revision: revision.clone(),
                backup: Some("backup-1".into()),
            },
        )
        .unwrap();
        assert_eq!(inspect().base, Some(revision.clone()));
        assert!(
            !fs::read_to_string(dir.path().join(FILE))
                .unwrap()
                .contains("character")
        );
        call("ws://one", "a", Change::Disable).unwrap();
        assert!(call("ws://one", "a", fetch()).unwrap().docs.is_none());
    }
}
