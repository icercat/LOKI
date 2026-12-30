//! Choices that belong to this app on this computer, not to the host.

use std::{fs, io, path::Path};

use serde::{Deserialize, Serialize};

const PREFS_FILE: &str = "app.json";
pub const DEFAULT_SHORTCUT: &str = "Control+Alt+KeyO";
pub(crate) const KEYCHAIN_SERVICE: &str = "com.icercat.loki.omni";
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
    /// The folder name of the theme, or empty for the built-in one.
    pub theme: String,
    pub avatar: AvatarPrefs,
    pub watch: WatchPrefs,
    /// Opens the quick window. `None` until the user chooses.
    pub shortcut: Option<String>,
}

impl Prefs {
    /// Empty when the user turned it off.
    pub fn shortcut(&self) -> &str {
        self.shortcut.as_deref().unwrap_or(DEFAULT_SHORTCUT)
    }
}

/// The character on the desktop.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AvatarPrefs {
    pub shown: bool,
    /// How tall it stands, in points.
    pub size: u32,
    /// Whether it walks about by itself.
    pub roams: bool,
    /// Constrain autonomous walks to the display where the user left the pet.
    pub single_screen: bool,
    /// Keep the avatar and its bubble inside the monitor work area.
    pub bounded: bool,
    pub pranks: bool,
    /// Where its window was left, in physical pixels.
    pub place: Option<(i32, i32)>,
}

/// Whether the character glances at the screen, and how often.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct WatchPrefs {
    /// Off until someone turns it on: the screen can show anything.
    pub enabled: bool,
    pub every_minutes: u32,
    pub lively: bool,
    pub threshold: Option<u32>,
    pub local_vision: bool,
    pub on_shout: bool,
    pub game_title: String,
    pub game_cooldown: u32,
    #[serde(default, deserialize_with = "loki_core::slots::read_commentary")]
    pub commentary: Vec<loki_core::slots::Commentary>,
    pub game: bool,
    /// Window id and process id. Never reuse a handle after a restart.
    pub target: Option<[u32; 2]>,
    /// A model that sees pictures, or empty for the one that chats.
    pub model: String,
    /// The service that was named when the user turned it on. Pictures go to no
    /// other one.
    pub service: String,
    /// The remote host pictures go through, or empty for the one in this app.
    pub host: String,
}

impl WatchPrefs {
    pub fn minimum_score(&self) -> u32 {
        self.threshold
            .unwrap_or(if self.lively { 4 } else { 7 })
            .min(10)
    }
}

impl Default for WatchPrefs {
    fn default() -> Self {
        Self {
            enabled: false,
            every_minutes: 5,
            lively: true,
            threshold: None,
            local_vision: false,
            on_shout: false,
            game_title: String::new(),
            game_cooldown: 20,
            commentary: vec![loki_core::slots::Commentary::Normal],
            game: false,
            target: None,
            model: String::new(),
            service: String::new(),
            host: String::new(),
        }
    }
}

impl Default for AvatarPrefs {
    fn default() -> Self {
        Self {
            shown: false,
            size: 150,
            roams: true,
            single_screen: true,
            bounded: true,
            pranks: false,
            place: None,
        }
    }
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
        let mut saved = self.clone();
        saved.watch.target = None;
        if saved.watch.game {
            saved.watch.enabled = false;
        }
        fs::write(&draft, serde_json::to_vec_pretty(&saved)?)?;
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

#[cfg(windows)]
pub fn forget_token() -> keyring::Result<()> {
    match keyring::Entry::new(KEYCHAIN_SERVICE, KEYCHAIN_USER)?.delete_credential() {
        Err(keyring::Error::NoEntry) => Ok(()),
        result => result,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn older_avatars_stay_on_screen_by_default() {
        let old: AvatarPrefs = serde_json::from_str(r#"{"shown":true,"roams":false}"#).unwrap();
        assert!(old.bounded);
        assert!(old.single_screen);
        assert!(!old.roams);
        let free_drag: AvatarPrefs = serde_json::from_str(r#"{"bounded":false}"#).unwrap();
        assert!(free_drag.single_screen);
        assert!(!free_drag.bounded);
    }

    #[test]
    fn old_watch_settings_preserve_the_single_style() {
        let old: WatchPrefs =
            serde_json::from_str(r#"{"commentary":"playful","every_minutes":3}"#).unwrap();
        assert_eq!(old.commentary, vec![loki_core::slots::Commentary::Playful]);
        assert_eq!(old.every_minutes, 3);
        let saved = serde_json::to_value(old).unwrap();
        assert_eq!(saved["commentary"], serde_json::json!(["playful"]));
    }

    #[test]
    fn game_windows_are_only_shared_for_the_current_session() {
        let folder = tempfile::tempdir().unwrap();
        let mut prefs = Prefs::default();
        prefs.watch.game = true;
        prefs.watch.enabled = true;
        prefs.watch.target = Some([12, 34]);
        prefs.watch.commentary = vec![
            loki_core::slots::Commentary::Roast,
            loki_core::slots::Commentary::Helpful,
        ];
        prefs.save(folder.path()).unwrap();
        let saved = Prefs::load(folder.path());
        assert!(saved.watch.game);
        assert!(!saved.watch.enabled);
        assert_eq!(saved.watch.target, None);
        assert_eq!(saved.watch.commentary, prefs.watch.commentary);
        assert!(prefs.watch.enabled);
    }

    #[test]
    fn choices_survive_a_restart_and_a_broken_file_means_defaults() {
        let folder = tempfile::tempdir().unwrap();
        assert_eq!(Prefs::load(folder.path()), Prefs::default());
        assert_eq!(Prefs::default().shortcut(), DEFAULT_SHORTCUT);
        let prefs = Prefs {
            mode: Mode::Remote,
            remote_url: "ws://192.168.1.5:25654/v1/ws".into(),
            sharing: true,
            key_url: None,
            theme: "bolt".into(),
            avatar: AvatarPrefs {
                shown: true,
                size: 200,
                roams: false,
                single_screen: false,
                bounded: true,
                pranks: false,
                place: Some((-40, 90)),
            },
            watch: WatchPrefs {
                enabled: true,
                every_minutes: 15,
                lively: true,
                threshold: Some(3),
                local_vision: false,
                on_shout: false,
                game_title: String::new(),
                game_cooldown: 20,
                commentary: vec![loki_core::slots::Commentary::Normal],
                game: false,
                target: None,
                model: "eyes".into(),
                service: "http://a/v1".into(),
                host: "ws://192.168.1.5:25654/v1/ws".into(),
            },
            shortcut: Some(String::new()),
        };
        prefs.save(folder.path()).unwrap();
        assert_eq!(Prefs::load(folder.path()), prefs);
        fs::write(folder.path().join(PREFS_FILE), "{").unwrap();
        assert_eq!(Prefs::load(folder.path()), Prefs::default());
    }
}
