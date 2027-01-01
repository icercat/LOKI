//! Owns the host that runs inside the app and the choice of which host to use.

use std::{
    collections::HashMap,
    net::{Ipv4Addr, SocketAddr, TcpListener},
    path::PathBuf,
    sync::Arc,
    time::Duration,
};

use loki_core::{
    StoreError,
    slots::{Onlooker, Speaker},
};
use loki_helpers::Job;
use loki_providers::{VoiceSetting, build_hearing, build_onlooker, build_slots, build_voice};
use loki_server::{
    Host, HostConfig, HostError, HostOptions, check_dream, exam_result, load_personality,
    load_secrets, network_address, store_secret,
    vram_budget::{Budget, Side},
};
use serde::Serialize;
use toml::Table;
use uuid::Uuid;

use crate::{
    files::{self, FileSettings},
    memory::{self, MemorySettings},
    model::{self, ModelChange, ModelSettings, StoredKey},
    prefs::{self, AvatarPrefs, Mode, Prefs, WatchPrefs},
    running::{self, CommandSettings, Exam},
    search::{self, SearchSettings},
    theme::{self, Theme, Themes},
    voice::{self, VoiceSettings},
};

const DEV_ORIGIN: &str = "http://localhost:1420";

#[derive(Debug, Clone, Serialize)]
pub struct Session {
    pub mode: Mode,
    pub url: String,
    pub token: String,
    pub device_name: String,
    pub error: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct Settings {
    mode: Mode,
    remote_url: String,
    model: ModelSettings,
    memory: MemorySettings,
    voice: VoiceSettings,
    hearing: VoiceSettings,
    search: SearchSettings,
    dream: DreamSettings,
    commands: CommandSettings,
    files: FileSettings,
    /// How the reviewer did, if it was examined.
    exam: Option<Exam>,
    avatar: AvatarPrefs,
    watch: WatchPrefs,
    shortcut: String,
    shortcut_problem: Option<String>,
    sharing: bool,
    addresses: Vec<String>,
    data_dir: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DreamSettings {
    enabled: bool,
    idle_minutes: u32,
}

pub struct Shell {
    pub data_dir: PathBuf,
    pub themes: Themes,
    prefs: Prefs,
    host: Option<Host>,
    local_stress: loki_server::stress::Controller,
    pub local_budget: Arc<Budget>,
    pub restart_signal: Arc<tokio::sync::Notify>,
    /// Owned by this device even when the chat host is on another computer.
    speaker: Option<Arc<dyn Speaker>>,
    /// Made anew on every launch and never written down.
    owner_token: String,
}

fn explain(error: &HostError) -> String {
    match error {
        HostError::InUse(_) => "另一個 Loki 正在使用這份資料，請先關閉它".into(),
        HostError::Listen { address, .. } => port_taken(address.port()),
        HostError::Config(error) => format!("設定檔有誤：{error}"),
        HostError::Slot(error) => format!("設定檔有誤：{error}"),
        HostError::Store(StoreError::InUse) => "另一個 Loki 正在使用這個資料庫，請先關閉它".into(),
        HostError::Store(StoreError::Config(error)) => format!("設定檔有誤：[storage] {error}"),
        HostError::Store(StoreError::Database(error)) => format!("無法使用資料庫：{error}"),
        other => format!("無法開啟資料：{other}"),
    }
}

/// Who looks at a picture of the screen.
pub enum Viewer {
    LocalVision,
    Here(Arc<dyn Onlooker>),
    /// The model of the host at this address, as far as the user agreed.
    Host {
        url: String,
        model: String,
        service: String,
    },
}

fn port_taken(port: u16) -> String {
    format!("連接埠 {port} 已被其他程式使用")
}

fn describe(error: impl std::fmt::Display) -> String {
    format!("無法儲存設定：{error}")
}

impl Shell {
    fn stress(&self) -> &loki_server::stress::Controller {
        self.host
            .as_ref()
            .map(Host::stress)
            .unwrap_or(&self.local_stress)
    }

    pub fn stress_active(&self) -> bool {
        self.stress().active() || self.local_stress.active()
    }

    /// Embedded onlookers bypass the socket. Local vision uses the desktop
    /// budget only, and remote onlookers check their own server on arrival.
    pub fn watch_budgets(&self) -> (Arc<Budget>, Option<Arc<Budget>>) {
        let server = if self.prefs.mode == Mode::Embedded && !self.watch().local_vision {
            self.host.as_ref().map(Host::vram_budget)
        } else {
            None
        };
        (Arc::clone(&self.local_budget), server)
    }

    pub fn vram_stress(
        &self,
        command: loki_server::stress::Command,
    ) -> Result<loki_server::stress::Snapshot, String> {
        let watch = self.watch();
        let location = loki_server::stress::Location::Desktop {
            embedded: self.prefs.mode == Mode::Embedded,
            watch_enabled: watch.enabled,
            local_vision: watch.local_vision,
            watch_model: &watch.model,
        };
        self.stress().apply(&self.data_dir, location, command)
    }

    #[cfg(windows)]
    pub fn update_idle(&self, quiet_for: Duration) -> bool {
        !self.stress_active()
            && self
                .host
                .as_ref()
                .is_none_or(|host| host.can_update(quiet_for))
    }

    #[cfg(windows)]
    pub fn reserve_update(&self, quiet_for: Duration) -> bool {
        !self.stress_active()
            && self
                .host
                .as_ref()
                .is_none_or(|host| host.reserve_update(quiet_for))
    }

    pub fn new(data_dir: PathBuf) -> Self {
        Self {
            prefs: Prefs::load(&data_dir),
            local_stress: loki_server::stress::Controller::default(),
            local_budget: Budget::open(&data_dir, Side::Desktop),
            themes: Themes::new(&data_dir),
            data_dir,
            host: None,
            restart_signal: Arc::new(tokio::sync::Notify::new()),
            speaker: None,
            owner_token: format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple()),
        }
    }

    pub async fn stop_host(&mut self) {
        self.local_stress.cancel();
        if let Some(host) = self.host.take() {
            host.stop().await;
        }
    }

    /// The chosen theme, or the built-in one when its folder is gone or broken.
    pub fn theme(&self) -> Result<Theme, String> {
        let chosen = &self.prefs.theme;
        if !chosen.is_empty() {
            match self.themes.get(chosen) {
                Ok(theme) => return Ok(theme),
                Err(problem) => tracing::warn!(%chosen, %problem, "using the built-in theme"),
            }
        }
        self.themes.get(theme::BUILT_IN)
    }

    /// Synchronization must never silently substitute a fallback for a
    /// selected character that is temporarily unreadable.
    pub(crate) fn prompt_documents(&self) -> Result<loki_server::prompts::PromptDocs, String> {
        let id = if self.prefs.theme.is_empty() {
            theme::BUILT_IN
        } else {
            &self.prefs.theme
        };
        let selected = self
            .themes
            .get(id)
            .map_err(|_| "目前的主題無法讀取，已暫停同步")?;
        let source = self.themes.personality_file(id);
        if selected.personality.is_some() && source.is_none() {
            return Err("主題個性檔已變更，請重新同步".into());
        }
        if source.is_none()
            && matches!(self.data_dir.join("personality.md").try_exists(), Ok(false))
        {
            load_personality(&self.data_dir, None).map_err(|_| "無法建立預設個性檔")?;
        }
        loki_server::prompts::read(&self.data_dir, source.as_deref())
    }

    pub async fn use_theme(&mut self, id: &str) -> Result<(), String> {
        self.themes.get(id)?;
        self.save_prefs(Prefs {
            theme: id.to_owned(),
            ..self.prefs.clone()
        })?;
        self.release_voice().await;
        // The next session starts the host again, with the new personality.
        self.stop_host().await;
        Ok(())
    }

    pub async fn delete_theme(&mut self, id: &str) -> Result<(), String> {
        if self.themes.get(id).is_ok_and(|theme| theme.built_in) {
            return Err("內建主題不能刪除".into());
        }
        if self.prefs.theme == id {
            self.use_theme(theme::BUILT_IN).await?;
        }
        self.themes.delete(id)
    }

    pub fn show_for_login(&mut self) {
        self.prefs.avatar.shown = true;
    }

    pub fn avatar(&self) -> AvatarPrefs {
        self.prefs.avatar
    }

    pub fn save_avatar(&mut self, avatar: AvatarPrefs) -> Result<(), String> {
        self.save_prefs(Prefs {
            avatar,
            ..self.prefs.clone()
        })
    }

    pub fn shortcut(&self) -> &str {
        self.prefs.shortcut()
    }

    pub fn save_shortcut(&mut self, shortcut: &str) -> Result<(), String> {
        self.save_prefs(Prefs {
            shortcut: Some(shortcut.to_owned()),
            ..self.prefs.clone()
        })
    }

    pub fn watch(&self) -> &WatchPrefs {
        &self.prefs.watch
    }

    pub async fn game_guide(&self, id: &str) -> Option<loki_core::slots::GameGuide> {
        Some(self.host.as_ref()?.game_guide(id).await)
    }

    /// Where the Codex program is, when the config file says so.
    pub fn codex_program(&self) -> String {
        let config = HostConfig::load(&self.data_dir).ok();
        config
            .iter()
            .flat_map(|config| [&config.model, &config.hearing])
            .filter(|table| table.get("kind").and_then(|kind| kind.as_str()) == Some(model::CODEX))
            .find_map(|table| table.get("program")?.as_str())
            .unwrap_or_default()
            .to_owned()
    }

    /// The service pictures would go to now from this app itself, if any.
    fn seeing_service(&self) -> Option<String> {
        let config = HostConfig::load(&self.data_dir).ok()?;
        let named = |name: &str| config.model.get(name)?.as_str();
        // Codex always goes to the same place, so its name says enough.
        let service = named("base_url").or(named("kind").filter(|kind| *kind == model::CODEX))?;
        (self.prefs.mode == Mode::Embedded).then(|| service.to_owned())
    }

    /// The remote host pictures would go through now, or empty.
    pub(crate) fn seeing_host(&self) -> &str {
        match self.prefs.mode {
            Mode::Embedded => "",
            Mode::Remote => &self.prefs.remote_url,
        }
    }

    /// Whether pictures would go where the user agreed to. Only a remote host
    /// knows which service it uses, so it compares that by itself.
    fn is_seeing_agreed(&self) -> bool {
        let watch = &self.prefs.watch;
        if watch.local_vision {
            return watch.service == "loki:local-vision" && watch.host.is_empty();
        }
        let is_same_service = match self.prefs.mode {
            Mode::Embedded => self.seeing_service().as_ref() == Some(&watch.service),
            Mode::Remote => !watch.service.is_empty(),
        };
        is_same_service && watch.host == self.seeing_host()
    }

    /// How often to look. `None` when it is off, the character is away, or the
    /// service is not the one the user agreed to.
    pub fn watching(&self) -> Option<Duration> {
        let watch = &self.prefs.watch;
        (watch.enabled
            && (!watch.game || watch.target.is_some())
            && self.prefs.avatar.shown
            && self.is_seeing_agreed())
        .then(|| Duration::from_secs(u64::from(watch.every_minutes) * 60))
    }

    pub fn save_watch(&mut self, watch: WatchPrefs) -> Result<(), String> {
        if watch.local_vision {
            return self.save_prefs(Prefs {
                watch: WatchPrefs {
                    service: "loki:local-vision".into(),
                    host: String::new(),
                    ..watch
                },
                ..self.prefs.clone()
            });
        }
        let service = match self.prefs.mode {
            Mode::Embedded => self.seeing_service().unwrap_or_default(),
            // The settings page read it from the host and showed it.
            Mode::Remote => watch.service,
        };
        if watch.enabled && self.prefs.mode == Mode::Remote && service.is_empty() {
            return Err("請到「設定 → 看螢幕」開啟".into());
        }
        let host = self.seeing_host().to_owned();
        self.save_prefs(Prefs {
            watch: WatchPrefs {
                service,
                host,
                ..watch
            },
            ..self.prefs.clone()
        })
    }

    /// Another service is another question to the user.
    fn stop_watching_elsewhere(&mut self) -> Result<(), String> {
        let watch = &self.prefs.watch;
        if !watch.enabled || self.is_seeing_agreed() {
            return Ok(());
        }
        self.save_watch(WatchPrefs {
            enabled: false,
            ..watch.clone()
        })
    }

    pub fn viewer(&self) -> Result<Viewer, String> {
        if self.prefs.watch.local_vision {
            return Ok(Viewer::LocalVision);
        }
        match self.prefs.mode {
            Mode::Embedded => self.onlooker().map(Viewer::Here),
            Mode::Remote => Ok(Viewer::Host {
                url: self.prefs.remote_url.clone(),
                model: self.prefs.watch.model.clone(),
                service: self.prefs.watch.service.clone(),
            }),
        }
    }

    /// Whoever looks at the screen, in the theme's character, with the service
    /// set up for the host inside this app.
    fn onlooker(&self) -> Result<Arc<dyn Onlooker>, String> {
        let config = HostConfig::load(&self.data_dir).map_err(|error| error.to_string())?;
        let secrets = load_secrets(&self.data_dir).map_err(|error| error.to_string())?;
        let instead = self
            .theme()
            .ok()
            .and_then(|theme| self.themes.personality_file(&theme.id));
        let fallback = load_personality(&self.data_dir, instead.as_deref())
            .map_err(|error| error.to_string())?;
        let personality = loki_server::prompts::read(&self.data_dir, instead.as_deref())
            .map_or(fallback, |docs| docs.combined());
        let secret = |name: &str| {
            std::env::var(name)
                .ok()
                .or_else(|| secrets.get(name).cloned())
        };
        build_onlooker(
            &config.model,
            &self.prefs.watch.model,
            &personality,
            &secret,
        )
        .map_err(|error| format!("設定不正確：{}", error.message))?
        .ok_or_else(|| "模擬模型看不到畫面，請先連接真正的模型".into())
    }

    fn shared_port(&self) -> Result<u16, HostError> {
        Ok(HostConfig::load(&self.data_dir)?.server.listen.port())
    }

    #[cfg(windows)]
    pub fn health_port(&self) -> Result<Option<u16>, ()> {
        match self.prefs.mode {
            Mode::Remote => Ok(None),
            Mode::Embedded => self
                .host
                .as_ref()
                .map(|host| Some(host.address().port()))
                .ok_or(()),
        }
    }

    async fn start_host(&mut self) -> Result<SocketAddr, HostError> {
        if let Some(host) = &self.host {
            return Ok(host.address());
        }
        let listen = if self.prefs.sharing {
            SocketAddr::from((Ipv4Addr::UNSPECIFIED, self.shared_port()?))
        } else {
            SocketAddr::from((Ipv4Addr::LOCALHOST, 0))
        };
        let theme = self.theme().ok();
        let host = Host::start(HostOptions {
            data_dir: self.data_dir.clone(),
            listen: Some(listen),
            owner_token: Some(self.owner_token.clone()),
            personality: theme
                .as_ref()
                .and_then(|theme| self.themes.personality_file(&theme.id)),
            allowed_origins: if tauri::is_dev() {
                vec![DEV_ORIGIN.to_owned()]
            } else {
                Vec::new()
            },
        })
        .await?;
        host.forward_restart(self.restart_signal.clone());
        let address = host.address();
        self.host = Some(host);
        Ok(address)
    }

    /// Starts the host if it is needed and not running, so asking again after
    /// a failure is also how to retry.
    pub async fn session(&mut self) -> Session {
        let mode = self.prefs.mode;
        let result = match mode {
            Mode::Embedded => self
                .start_host()
                .await
                .map(|address| {
                    let url = format!("ws://127.0.0.1:{}/v1/ws", address.port());
                    (url, self.owner_token.clone())
                })
                .map_err(|error| explain(&error)),
            Mode::Remote => prefs::load_token()
                .map(|token| (self.prefs.remote_url.clone(), token))
                .map_err(|error| {
                    tracing::error!(%error, "the keychain gave no token");
                    "讀不到鑰匙圈裡的權杖，請解鎖鑰匙圈，或到設定重新輸入".into()
                }),
        };
        let (url, token, error) = match result {
            Ok((url, token)) => (url, token, None),
            Err(error) => {
                tracing::error!(%error, "no session");
                (String::new(), String::new(), Some(error))
            }
        };
        Session {
            mode,
            url,
            token,
            device_name: gethostname::gethostname().to_string_lossy().into_owned(),
            error,
        }
    }

    fn save_prefs(&mut self, prefs: Prefs) -> Result<(), String> {
        prefs.save(&self.data_dir).map_err(describe)?;
        self.prefs = prefs;
        Ok(())
    }

    pub async fn use_remote(&mut self, url: String, token: &str) -> Result<Session, String> {
        prefs::save_token(token).map_err(|error| {
            tracing::error!(%error, "the keychain refused the token");
            "無法把權杖存進系統的鑰匙圈，請解鎖鑰匙圈後再試一次"
        })?;
        self.save_prefs(Prefs {
            mode: Mode::Remote,
            remote_url: url,
            ..self.prefs.clone()
        })?;
        self.stop_watching_elsewhere()?;
        self.stop_host().await;
        Ok(self.session().await)
    }

    pub async fn use_embedded(&mut self) -> Result<Session, String> {
        self.local_stress.cancel();
        self.save_prefs(Prefs {
            mode: Mode::Embedded,
            ..self.prefs.clone()
        })?;
        self.stop_watching_elsewhere()?;
        Ok(self.session().await)
    }

    /// Keep the desktop host in this process, with the same prefs and data directory.
    pub async fn restart_embedded(&mut self) -> Result<Session, String> {
        if self.prefs.mode != Mode::Embedded {
            return Err("請先切換到內建主機".into());
        }
        loki_server::check_settings(&self.data_dir).map_err(describe)?;
        self.stop_host().await;
        Ok(self.session().await)
    }

    pub async fn server_command(
        &mut self,
        line: &str,
    ) -> Result<(String, Option<Session>), String> {
        if self.prefs.mode != Mode::Embedded {
            return Err("請在執行內建主機的電腦上輸入管理指令".into());
        }
        if line.lines().count() != 1 || line.len() > 512 {
            return Err("請一次輸入一行指令".into());
        }
        let mut words = line.split_whitespace();
        if matches!(
            words.clone().next(),
            Some("loki-server" | "loki-server.exe" | r".\loki-server.exe")
        ) {
            words.next();
        }
        let words = words.collect::<Vec<_>>();
        let folder = &self.data_dir;
        let config = HostConfig::load(folder).map_err(describe)?;
        let mut result = None;
        let output: String = match words.as_slice() {
            ["help"] => "status · device list · config get server.settings_device · config set server.settings_device ID · device unmanage · restart".into(),
            ["status"] => format!("{} · 管理裝置：{}",self.host.as_ref().map(|host|host.address().to_string()).unwrap_or_else(|| "已停止".into()), config.server.settings_device.as_deref().unwrap_or("尚未指定")),
            ["config","get","server.settings_device"] => config.server.settings_device.unwrap_or_else(|| "尚未指定".into()),
            ["restart"] => {
                result = Some(self.restart_embedded().await?);
                "已重新啟動內建主機".into()
            }
            ["device","list"] => {
                let store = loki_server::open_configured_store(folder).await.map_err(describe)?;
                let devices = store.devices().await.map_err(describe)?;
                if devices.is_empty() { "尚未加入裝置".into() } else {
                    devices.iter().map(|d| format!("{}  {}", d.id,d.name)).collect::<Vec<_>>().join("\n")
                }
            }
            ["device","unmanage"] => {
                let mut server = config.server;
                server.settings_device = None;
                HostConfig::replace_table(folder, "server", &Table::try_from(server).map_err(describe)?).map_err(describe)?;
                result = Some(self.restart_embedded().await?);
                "已取消遠端管理權限並重啟".into()
            }
            ["config","set","server.settings_device",id] => {
                let store = loki_server::open_configured_store(folder).await.map_err(describe)?;
                let id = id.trim_matches('"');
                if !store.device_is_active(id).await.map_err(describe)? {
                    return Err("裝置 ID 不存在或已撤銷，請先執行 device list".into());
                }
                loki_server::set_setting(folder, "server.settings_device", &format!("{id:?}")).map_err(describe)?;
                "已指定管理裝置，請執行 restart 套用".into()
            }
            _ => return Err("不支援此指令，輸入 help 查看清單".into()),
        };
        Ok((output, result))
    }

    pub async fn set_sharing(&mut self, sharing: bool) -> Result<Session, String> {
        let before = self.prefs.clone();
        if sharing {
            // Find out before stopping the host that works.
            let port = self.shared_port().map_err(|error| explain(&error))?;
            TcpListener::bind((Ipv4Addr::UNSPECIFIED, port)).map_err(|_| port_taken(port))?;
        }
        self.stop_host().await;
        self.prefs.sharing = sharing;
        if let Err(error) = self.start_host().await {
            // The port was taken: go back to the arrangement that worked.
            self.prefs = before;
            if let Err(error) = self.start_host().await {
                tracing::error!(%error, "the earlier host did not come back");
            }
            return Err(explain(&error));
        }
        self.save_prefs(self.prefs.clone())?;
        Ok(self.session().await)
    }

    pub fn settings(&self, shortcut_problem: Option<String>) -> Settings {
        // A broken config is reported by the session; here it reads as empty.
        let config = HostConfig::load(&self.data_dir).ok();
        let secrets = load_secrets(&self.data_dir).unwrap_or_default();
        let commands = config
            .as_ref()
            .map(|config| running::describe(&config.commands))
            .unwrap_or_default();
        let files = config
            .as_ref()
            .map(|config| files::describe(&config.tools))
            .unwrap_or_default();
        let search = config
            .as_ref()
            .map(|config| config.search.clone())
            .unwrap_or_default();
        let dream = config
            .as_ref()
            .map(|config| config.dream.clone())
            .unwrap_or_default();
        let (table, memory, voice, hearing) = config
            .map(|config| (config.model, config.memory, config.voice, config.hearing))
            .unwrap_or_default();
        let port = self.host.as_ref().map(|host| host.address().port());
        let addresses = match (self.prefs.sharing, network_address(), port) {
            (true, Some(address), Some(port)) => vec![format!("{address}:{port}")],
            _ => Vec::new(),
        };
        Settings {
            mode: self.prefs.mode,
            remote_url: self.prefs.remote_url.clone(),
            model: model::describe(&table, self.stored_key(&table, &secrets).as_ref()),
            memory: memory::describe(&memory, &secrets),
            voice: voice::describe(&voice),
            hearing: voice::describe(&hearing),
            search: search::describe(&search, &secrets),
            dream: DreamSettings {
                enabled: dream.enabled,
                idle_minutes: dream.idle_minutes,
            },
            commands,
            files,
            exam: exam_result(&self.data_dir).ok().flatten().map(Exam::from),
            avatar: self.prefs.avatar,
            watch: self.prefs.watch.clone(),
            shortcut: self.prefs.shortcut().to_owned(),
            shortcut_problem,
            sharing: self.prefs.sharing,
            addresses,
            data_dir: self.data_dir.display().to_string(),
        }
    }

    pub async fn apply_model(&mut self, change: ModelChange) -> Result<Session, String> {
        let config = HostConfig::load(&self.data_dir).map_err(|error| error.to_string())?;
        let secrets = load_secrets(&self.data_dir).map_err(|error| error.to_string())?;
        let stored = self.stored_key(&config.model, &secrets);
        let table = model::changed(&config.model, &change, stored.as_ref())?;
        let new_key = change.api_key.as_deref();

        // Refuse a bad form before anything is written or stopped.
        let secret = |name: &str| match new_key {
            Some(key) if name == model::KEY_NAME => Some(key.to_owned()),
            _ => std::env::var(name)
                .ok()
                .or_else(|| secrets.get(name).cloned()),
        };
        build_slots(&table, &config.context, &config.memory, &secret)
            .map_err(|error| format!("設定不正確：{}", error.message))?;

        if new_key.is_some() {
            store_secret(&self.data_dir, model::KEY_NAME, new_key).map_err(describe)?;
        }
        // Kept across a switch to another source, for this address only.
        let key_url = match new_key {
            Some(_) => Some(change.base_url.clone()),
            None => stored
                .filter(|key| key.name == model::KEY_NAME)
                .map(|key| key.url)
                .or_else(|| self.prefs.key_url.clone()),
        };
        self.save_prefs(Prefs {
            key_url,
            ..self.prefs.clone()
        })?;
        HostConfig::replace_table(&self.data_dir, "model", &table).map_err(describe)?;
        self.stop_watching_elsewhere()?;
        self.stop_host().await;
        Ok(self.session().await)
    }

    /// On its own, because what it borrows must be gone before any waiting.
    fn create_speaker(
        &self,
        table: &Table,
        secrets: &HashMap<String, String>,
    ) -> Result<Option<Arc<dyn Speaker>>, String> {
        let secret = |name: &str| {
            std::env::var(name)
                .ok()
                .or_else(|| secrets.get(name).cloned())
        };
        let theme = self.theme().ok();
        let setting = VoiceSetting {
            character: theme.as_ref().map(|theme| theme.manifest.voice.as_str()),
            data_dir: &self.data_dir,
            secret: &secret,
        };
        build_voice(table, &setting).map_err(|error| format!("設定不正確：{}", error.message))
    }

    /// Clone the provider before waiting for audio so a slow voice cannot block the app.
    pub fn preview_speaker(&self, change: VoiceSettings) -> Result<Arc<dyn Speaker>, String> {
        let config = HostConfig::load(&self.data_dir).map_err(describe)?;
        let secrets = load_secrets(&self.data_dir).map_err(describe)?;
        let table = voice::changed(&config.voice, &change);
        self.create_speaker(&table, &secrets)?
            .ok_or_else(|| "請先開啟朗讀".into())
    }

    pub fn local_speaker(&mut self) -> Result<Arc<dyn Speaker>, String> {
        if self.speaker.is_none() {
            let config = HostConfig::load(&self.data_dir).map_err(describe)?;
            let secrets = load_secrets(&self.data_dir).map_err(describe)?;
            self.speaker = self.create_speaker(&config.voice, &secrets)?;
        }
        self.speaker
            .clone()
            .ok_or_else(|| "請先在這台裝置的語音設定開啟朗讀".into())
    }

    pub async fn release_voice(&mut self) {
        self.speaker = None;
        // A preview may be the only owner of the built-in voice.
        loki_providers::BuiltInSpeaker::stop_local_voice().await;
    }

    pub async fn apply_voice(&mut self, change: VoiceSettings) -> Result<(), String> {
        let config = HostConfig::load(&self.data_dir).map_err(describe)?;
        let secrets = load_secrets(&self.data_dir).map_err(describe)?;
        let table = voice::changed(&config.voice, &change);
        let next = self.create_speaker(&table, &secrets)?;
        HostConfig::replace_table(&self.data_dir, "voice", &table).map_err(describe)?;
        if voice::describe(&table).kind != voice::BUILT_IN {
            self.release_voice().await;
        }
        self.speaker = next;
        Ok(())
    }

    pub async fn apply_hearing(&mut self, change: VoiceSettings) -> Result<Session, String> {
        let config = HostConfig::load(&self.data_dir).map_err(|error| error.to_string())?;
        let secrets = load_secrets(&self.data_dir).map_err(|error| error.to_string())?;
        let table = voice::changed(&config.hearing, &change);
        let secret = |name: &str| {
            std::env::var(name)
                .ok()
                .or_else(|| secrets.get(name).cloned())
        };
        build_hearing(&table, &secret).map_err(|error| format!("設定不正確：{}", error.message))?;
        HostConfig::replace_table(&self.data_dir, "hearing", &table).map_err(describe)?;
        self.stop_host().await;
        Ok(self.session().await)
    }

    /// Turns off what a helper does before the helper goes away.
    pub async fn leave_helper(&mut self, job: Job) -> Result<Session, String> {
        let config = HostConfig::load(&self.data_dir).map_err(describe)?;
        let off = |table: &Table| {
            let is_used = voice::describe(table).kind == voice::BUILT_IN;
            is_used.then(|| VoiceSettings {
                kind: voice::OFF.into(),
                voice: String::new(),
                base_url: String::new(),
                denoise: None,
            })
        };
        match job {
            Job::Vision => {
                if self.prefs.watch.local_vision && self.prefs.watch.enabled {
                    return Err("請先關閉定時看螢幕再移除本機模型".into());
                }
                Ok(self.session().await)
            }
            Job::Voice => match off(&config.voice) {
                Some(change) => {
                    self.apply_voice(change).await?;
                    Ok(self.session().await)
                }
                None => Ok(self.session().await),
            },
            Job::Hearing => match off(&config.hearing) {
                Some(change) => self.apply_hearing(change).await,
                None => Ok(self.session().await),
            },
            Job::Memory => {
                if let Some(table) = memory::without_helper(&config.memory) {
                    HostConfig::replace_table(&self.data_dir, "memory", &table)
                        .map_err(describe)?;
                    self.stop_host().await;
                }
                Ok(self.session().await)
            }
        }
    }

    /// A host that cannot start would take the switch with it.
    fn check_dream(&self, config: &HostConfig) -> Result<(), String> {
        let secrets = load_secrets(&self.data_dir).map_err(describe)?;
        let secret = |name: &str| {
            std::env::var(name)
                .ok()
                .or_else(|| secrets.get(name).cloned())
        };
        check_dream(config, &secret).map_err(|error| format!("設定不正確：{}", error.message))
    }

    pub async fn set_dreaming(&mut self, enabled: bool) -> Result<Session, String> {
        let mut config = HostConfig::load(&self.data_dir).map_err(describe)?;
        config.dream.enabled = enabled;
        self.check_dream(&config)?;
        let table = Table::try_from(config.dream).map_err(describe)?;
        HostConfig::replace_table(&self.data_dir, "dream", &table).map_err(describe)?;
        self.stop_host().await;
        Ok(self.session().await)
    }

    pub async fn apply_commands(&mut self, change: CommandSettings) -> Result<Session, String> {
        let config = running::changed(&change, &self.data_dir)?;
        let table = Table::try_from(config).map_err(describe)?;
        HostConfig::replace_table(&self.data_dir, "commands", &table).map_err(describe)?;
        self.stop_host().await;
        Ok(self.session().await)
    }

    /// The host learns how its reviewer did when it starts.
    pub async fn adopt_exam(&mut self) -> Session {
        self.stop_host().await;
        self.session().await
    }

    /// The stored key, when `base_url` is the address it belongs to.
    pub fn key_for(&self, base_url: &str) -> Option<String> {
        let config = HostConfig::load(&self.data_dir).ok()?;
        let secrets = load_secrets(&self.data_dir).ok()?;
        self.stored_key(&config.model, &secrets)
            .filter(|key| key.is_for(base_url))
            .map(|key| key.value)
    }

    fn stored_key(&self, table: &Table, secrets: &HashMap<String, String>) -> Option<StoredKey> {
        model::stored_key(table, secrets, self.prefs.key_url.as_deref())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ollama(model: &str) -> ModelChange {
        ModelChange {
            kind: "openai_compatible".into(),
            base_url: "http://127.0.0.1:11434/v1".into(),
            model: model.into(),
            api_key: None,
            limits: None,
        }
    }

    #[tokio::test]
    async fn daily_themes_survive_restart_in_both_modes_without_changing_the_host() {
        for mode in [Mode::Remote, Mode::Embedded] {
            let dir = tempfile::tempdir().unwrap();
            let mut shell = Shell::new(dir.path().to_owned());
            shell.prefs.mode = mode;
            shell.prefs.remote_url = "ws://192.168.1.5:25654/v1/ws".into();
            for id in [
                "frostey-rabbit",
                "loki-night-owl",
                "loki-frostfire",
                "loki-classic",
                "loki",
            ] {
                shell.use_theme(id).await.unwrap();
                assert!(shell.delete_theme(id).await.is_err());
                shell = Shell::new(dir.path().to_owned());
                assert_eq!(shell.theme().unwrap().id, id);
                assert_eq!(shell.prefs.mode, mode);
                assert_eq!(shell.prefs.remote_url, "ws://192.168.1.5:25654/v1/ws");
            }
        }
    }

    #[tokio::test]
    async fn server_management_is_local_and_never_interprets_shell_programs() {
        let folder = tempfile::tempdir().unwrap();
        let mut shell = Shell::new(folder.path().to_owned());
        shell.prefs.mode = Mode::Embedded;
        assert!(shell.server_command("loki-server status").await.is_ok());
        assert!(shell.server_command("device list").await.is_ok());
        for command in [
            "device list; echo surprise",
            "restart\nstatus",
            "config set server.settings_device unknown",
            "config set server.listen 0.0.0.0:1",
        ] {
            assert!(shell.server_command(command).await.is_err());
        }
        let store = loki_server::open_configured_store(folder.path())
            .await
            .unwrap();
        let (device, _) = store.add_device("test").await.unwrap();
        let grant = format!(
            "loki-server config set server.settings_device {}",
            device.id
        );
        shell.server_command(&grant).await.unwrap();
        let (value, _) = shell
            .server_command("config get server.settings_device")
            .await
            .unwrap();
        assert_eq!(value, device.id);
        shell.prefs.mode = Mode::Remote;
        assert!(shell.server_command("restart").await.is_err());
    }

    #[tokio::test]
    async fn a_first_launch_runs_its_own_private_host() {
        let folder = tempfile::tempdir().unwrap();
        let mut shell = Shell::new(folder.path().to_owned());
        let session = shell.session().await;
        assert_eq!(session.error, None);
        assert!(session.url.starts_with("ws://127.0.0.1:"));
        assert_eq!(shell.settings(None).model.kind, "scripted");

        let mut second = Shell::new(folder.path().to_owned());
        assert!(
            second
                .session()
                .await
                .error
                .unwrap()
                .contains("另一個 Loki")
        );
        shell.stop_host().await;
        assert_eq!(second.session().await.error, None, "asking again retries");
        second.stop_host().await;
    }

    #[tokio::test]
    async fn a_bad_model_form_changes_nothing() {
        let folder = tempfile::tempdir().unwrap();
        let mut shell = Shell::new(folder.path().to_owned());
        let before = shell.session().await;
        assert!(shell.apply_model(ollama("")).await.is_err());
        assert_eq!(shell.settings(None).model.kind, "scripted");
        assert_eq!(
            shell.session().await.url,
            before.url,
            "the host kept running"
        );

        let mut change = ollama("m");
        change.limits = Some(model::TokenLimits {
            context_tokens: 4096,
            max_output_tokens: 4096,
        });
        assert!(shell.apply_model(change).await.is_err());
        assert_eq!(shell.session().await.url, before.url);
        let limits = model::TokenLimits {
            context_tokens: 16384,
            max_output_tokens: 4096,
        };
        let session = shell
            .apply_model(ModelChange {
                limits: Some(limits),
                ..ollama("m")
            })
            .await
            .unwrap();
        assert_eq!(session.error, None);
        assert_eq!(shell.settings(None).model.model, "m");
        assert_eq!(shell.settings(None).model.limits, Some(limits));
        shell.stop_host().await;
    }

    #[tokio::test]
    async fn a_key_survives_a_switch_away_and_back_but_serves_one_address() {
        let folder = tempfile::tempdir().unwrap();
        let mut shell = Shell::new(folder.path().to_owned());
        let service = |api_key: Option<&str>| ModelChange {
            base_url: "https://one.example/v1".into(),
            api_key: api_key.map(str::to_owned),
            ..ollama("m")
        };
        shell.apply_model(service(Some("secret"))).await.unwrap();
        shell.apply_model(ollama("m")).await.unwrap();
        assert_eq!(shell.key_for("http://127.0.0.1:11434/v1"), None);
        assert_eq!(
            shell.key_for("https://one.example/v1").as_deref(),
            Some("secret")
        );

        let session = shell.apply_model(service(None)).await.unwrap();
        assert_eq!(session.error, None);
        shell.stop_host().await;
    }

    #[tokio::test]
    async fn pictures_go_only_to_the_service_that_was_agreed_to() {
        let folder = tempfile::tempdir().unwrap();
        let mut shell = Shell::new(folder.path().to_owned());
        shell.apply_model(ollama("m")).await.unwrap();
        let on = || WatchPrefs {
            enabled: true,
            ..WatchPrefs::default()
        };
        shell.save_watch(on()).unwrap();
        assert_eq!(shell.watching(), None, "the character is away");
        shell
            .save_avatar(AvatarPrefs {
                shown: true,
                ..AvatarPrefs::default()
            })
            .unwrap();
        assert!(shell.watching().is_some());

        shell.apply_model(ollama("other")).await.unwrap();
        assert!(shell.watching().is_some(), "the same service");
        let cloud = ModelChange {
            base_url: "https://one.example/v1".into(),
            ..ollama("m")
        };
        shell.apply_model(cloud).await.unwrap();
        assert!(!shell.watch().enabled);

        shell.save_watch(on()).unwrap();
        assert!(shell.watching().is_some());
        // Changed by hand, behind the app's back.
        let config = HostConfig::path(folder.path());
        let text = std::fs::read_to_string(&config).unwrap();
        std::fs::write(&config, text.replace("one.example", "two.example")).unwrap();
        assert_eq!(shell.watching(), None);
        shell.stop_host().await;
    }

    #[tokio::test]
    async fn pictures_for_a_remote_host_go_only_through_that_one() {
        let folder = tempfile::tempdir().unwrap();
        let mut shell = Shell::new(folder.path().to_owned());
        shell.prefs.mode = Mode::Remote;
        shell.prefs.remote_url = "ws://one.example/v1/ws".into();
        shell.prefs.avatar.shown = true;
        let on = |service: &str| WatchPrefs {
            enabled: true,
            service: service.into(),
            ..WatchPrefs::default()
        };
        assert!(shell.save_watch(on("")).is_err(), "nobody named a service");
        shell.save_watch(on("http://127.0.0.1:11434/v1")).unwrap();
        assert_eq!(shell.watch().host, "ws://one.example/v1/ws");
        assert!(shell.watching().is_some());

        shell.prefs.remote_url = "ws://two.example/v1/ws".into();
        assert_eq!(shell.watching(), None);
        shell.stop_watching_elsewhere().unwrap();
        assert!(!shell.watch().enabled);

        // The same address means another computer once the host is this one.
        HostConfig::load(folder.path()).unwrap();
        let local =
            "kind = \"openai_compatible\"\nbase_url = \"http://127.0.0.1:11434/v1\"\nmodel = \"m\"";
        HostConfig::replace_table(folder.path(), "model", &local.parse().unwrap()).unwrap();
        shell.save_watch(on("http://127.0.0.1:11434/v1")).unwrap();
        shell.use_embedded().await.unwrap();
        assert_eq!(shell.watching(), None);
        assert!(!shell.watch().enabled);
        shell.stop_host().await;
    }

    #[tokio::test]
    async fn commands_are_off_until_turned_on_and_a_lost_folder_stops_nothing() {
        let folder = tempfile::tempdir().unwrap();
        let mut shell = Shell::new(folder.path().to_owned());
        shell.session().await;
        assert_eq!(shell.settings(None).commands, CommandSettings::default());

        let change = CommandSettings {
            enabled: true,
            folders: vec!["/away/disk".into()],
            reviewer: String::new(),
        };
        let session = shell.apply_commands(change.clone()).await.unwrap();
        assert_eq!(session.error, None);
        assert_eq!(shell.settings(None).commands, change);
        shell.stop_host().await;
    }

    #[tokio::test]
    async fn dreaming_is_turned_on_and_keeps_its_other_settings() {
        let folder = tempfile::tempdir().unwrap();
        let mut shell = Shell::new(folder.path().to_owned());
        shell.session().await;
        assert!(!shell.settings(None).dream.enabled);
        let path = HostConfig::path(folder.path());
        let text = std::fs::read_to_string(&path).unwrap();
        std::fs::write(
            &path,
            text.replace("idle_minutes = 30", "idle_minutes = 45"),
        )
        .unwrap();

        let session = shell.set_dreaming(true).await.unwrap();
        assert_eq!(session.error, None);
        let expected = DreamSettings {
            enabled: true,
            idle_minutes: 45,
        };
        assert_eq!(shell.settings(None).dream, expected);

        // A model with little room can do it too.
        shell.set_dreaming(false).await.unwrap();
        let small = "kind = \"openai_compatible\"\nbase_url = \"http://127.0.0.1:9/v1\"\nmodel = \"m\"\ncontext_tokens = 4096\nmax_output_tokens = 1024";
        let table = small.parse().unwrap();
        HostConfig::replace_table(folder.path(), "model", &table).unwrap();
        let session = shell.set_dreaming(true).await.unwrap();
        assert_eq!(session.error, None);

        // One that no host can start with is refused, and nothing changes.
        shell.set_dreaming(false).await.unwrap();
        let broken = small.replace("4096", "0").parse().unwrap();
        HostConfig::replace_table(folder.path(), "model", &broken).unwrap();
        assert!(shell.set_dreaming(true).await.is_err());
        assert!(!shell.settings(None).dream.enabled);
        shell.stop_host().await;
    }

    #[tokio::test]
    async fn a_taken_port_leaves_the_private_host_running() {
        let folder = tempfile::tempdir().unwrap();
        let mut shell = Shell::new(folder.path().to_owned());
        let before = shell.session().await;
        let taken = TcpListener::bind("0.0.0.0:0").unwrap();
        let path = HostConfig::path(folder.path());
        let text = std::fs::read_to_string(&path).unwrap();
        let port = taken.local_addr().unwrap().port().to_string();
        std::fs::write(
            &path,
            text.replace("127.0.0.1:25654", &format!("127.0.0.1:{port}")),
        )
        .unwrap();

        assert!(shell.set_sharing(true).await.unwrap_err().contains(&port));
        assert_eq!(shell.session().await.url, before.url);
        assert!(!shell.settings(None).sharing);
        shell.stop_host().await;
    }
}
