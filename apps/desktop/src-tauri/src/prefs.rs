//! Choices that belong to this app on this computer, not to the host.

use std::{fs, io, path::Path};

use serde::{Deserialize, Serialize};

const PREFS_FILE: &str = "app.json";
const KEYCHAIN_SERVICE: &str = "com.icercat.loki";
const KEYCHAIN_USER: &str = "remote-host";

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    #[default]
    Embedded,
    Remote,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Prefs {
    pub mode: Mode,
    pub remote_url: String,
    pub sharing: bool,
    /// The address the stored API key was entered for.
    pub key_url: Option<String>,
}

impl Prefs {
    /// An unreadable file means defaults: these choices are quick to remake.
    pub fn load(data_dir: &Path) -> Self {
        fs::read_to_string(data_dir.join(PREFS_FILE))
            .ok()
            .and_then(|text| {
                serde_json::from_str(&text)
                    .inspect_err(|error| tracing::warn!(%error, "ignored {PREFS_FILE}"))
                    .ok()
            })
            .unwrap_or_default()
    }

    pub fn save(&self, data_dir: &Path) -> io::Result<()> {
        fs::create_dir_all(data_dir)?;
        let draft = data_dir.join(format!("{PREFS_FILE}.new"));
        fs::write(&draft, serde_json::to_vec_pretty(self)?)?;
        fs::rename(draft, data_dir.join(PREFS_FILE))
    }
}

/// The remote host's token lives in the system keychain, never in a file.
pub fn load_token() -> keyring::Result<String> {
    keyring::Entry::new(KEYCHAIN_SERVICE, KEYCHAIN_USER)?.get_password()
}

pub fn save_token(token: &str) -> keyring::Result<()> {
    keyring::Entry::new(KEYCHAIN_SERVICE, KEYCHAIN_USER)?.set_password(token)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn choices_survive_a_restart_and_a_broken_file_means_defaults() {
        let folder = tempfile::tempdir().unwrap();
        assert_eq!(Prefs::load(folder.path()), Prefs::default());
        let prefs = Prefs {
            mode: Mode::Remote,
            remote_url: "ws://192.168.1.5:8765/v1/ws".into(),
            sharing: true,
            key_url: None,
        };
        prefs.save(folder.path()).unwrap();
        assert_eq!(Prefs::load(folder.path()), prefs);
        fs::write(folder.path().join(PREFS_FILE), "{").unwrap();
        assert_eq!(Prefs::load(folder.path()), Prefs::default());
    }
}
