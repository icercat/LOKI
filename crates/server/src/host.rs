use std::{
    collections::HashMap,
    fs::{self, File, TryLockError},
    io,
    net::SocketAddr,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
    time::{Duration, Instant},
};

use axum::{Router, routing::get};
use loki_core::{
    Dreamer, Engine, EngineSettings, Memories, Parts, Store, StoreError, slots::Transcriber,
    store::fail_unfinished,
};
use loki_providers::{
    AvatarStage, Pictures, Screens, SideJob, SlotError, Workshop, build_eyes, build_hearing,
    build_pictures, build_search, build_side_model, build_slots, build_tools,
};
use loki_stores::open_store;
use thiserror::Error;
use tokio::{net::TcpListener, sync::Semaphore, task::JoinHandle};
use tokio_util::sync::CancellationToken;

use crate::{
    config::{ConfigError, HostConfig, load_personality, load_secrets, secret_from},
    discovery::Answering,
    guard::build_guard,
    inbox::Inbox,
    socket,
};

pub(crate) const LOCK_FILE: &str = "loki.lock";
const OTHERS_LOOKING: Duration = Duration::from_secs(1);
const APP_ORIGINS: [&str; 3] = [
    "tauri://localhost",
    "http://tauri.localhost",
    "https://tauri.localhost",
];

#[derive(Debug, Error)]
pub enum HostError {
    #[error(transparent)]
    Config(#[from] ConfigError),
    #[error(transparent)]
    Slot(#[from] SlotError),
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error("another Loki is already using {0}")]
    InUse(PathBuf),
    #[error("cannot listen on {address}: {source}")]
    Listen {
        address: SocketAddr,
        source: io::Error,
    },
    #[error("{path}: {source}")]
    Io { path: PathBuf, source: io::Error },
}

pub struct HostOptions {
    pub data_dir: PathBuf,
    /// Overrides the config file.
    pub listen: Option<SocketAddr>,
    /// The app that runs this host connects with this and may manage devices.
    pub owner_token: Option<String>,
    pub allowed_origins: Vec<String>,
    /// Used instead of the personality file in the data folder.
    pub personality: Option<PathBuf>,
}

/// Room for a model that thinks first.
const DREAM_OUTPUT_TOKENS: u32 = 4_096;
const MAX_TRANSCRIBING: usize = 2;
const MAX_GREETING: usize = 16;

#[derive(Default)]
struct Activity {
    reserved: bool,
    in_flight: usize,
    /// Set when startup and the last outstanding operation have both ended.
    quiet_since: Option<Instant>,
}

impl Activity {
    fn idle_for(&self, quiet_for: Duration) -> bool {
        !self.reserved
            && self.in_flight == 0
            && self
                .quiet_since
                .is_some_and(|since| since.elapsed() >= quiet_for)
    }
}

/// Move this into the task before spawning it, and keep it through delivery
/// of the reply. Cancellation and disconnects release it too.
#[must_use]
pub(crate) struct Busy(Arc<Mutex<Activity>>);

impl Busy {
    fn begin(activity: &Arc<Mutex<Activity>>, passive: bool) -> Result<Option<Self>, &'static str> {
        let mut state = activity.lock().map_err(|_| "主機忙碌中，請稍後再試。")?;
        if state.reserved {
            return Err("主機正在更新，請稍後再試。");
        }
        Ok((!passive).then(|| {
            state.in_flight += 1;
            Self(Arc::clone(activity))
        }))
    }
}

impl Drop for Busy {
    fn drop(&mut self) {
        let mut activity = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        activity.in_flight -= 1;
        if activity.in_flight == 0 {
            activity.quiet_since = Some(Instant::now());
        }
    }
}

pub(crate) struct HostState {
    activity: Arc<Mutex<Activity>>,
    pub stress: crate::stress::Controller,
    pub budget: Arc<crate::vram_budget::Budget>,
    pub settings_device: Option<String>,
    pub embedded_restart: std::sync::OnceLock<Arc<tokio::sync::Notify>>,
    pub data_dir: PathBuf,
    pub settings_lock: tokio::sync::Mutex<()>,
    /// A trusted host-selected theme file, never a path supplied by a peer.
    pub personality_path: Option<PathBuf>,
    pub downloads:
        tokio::sync::Mutex<HashMap<loki_helpers::Job, tokio::task::JoinHandle<Result<(), String>>>>,
    pub engine: Engine,
    pub stage: Arc<AvatarStage>,
    pub screens: Arc<Screens>,
    pub transcriber: Option<Arc<dyn Transcriber>>,
    /// One model on one processor: more at a time only makes everyone wait.
    pub transcribing: Semaphore,
    pub pictures: Pictures,
    pub inbox: Inbox,
    /// Strangers may make the host keep a message each before they are known.
    pub greeting: Semaphore,
    pub host_name: String,
    pub owner_token: Option<String>,
    pub allowed_origins: Vec<String>,
    pub online: Mutex<HashMap<String, usize>>,
    pub stopping: CancellationToken,
}

impl HostState {
    /// Even passive requests must pass the gate, but they do not reset the clock.
    pub fn admit(&self, passive: bool) -> Result<Option<Busy>, &'static str> {
        Busy::begin(&self.activity, passive)
    }

    /// Read the two small source documents again for new turns. Never
    /// replace a working prompt with partial or invalid edits.
    pub fn refresh_prompt(&self) {
        let Ok(_guard) = self.settings_lock.try_lock() else {
            return;
        };
        if let Ok(docs) = crate::prompts::read(&self.data_dir, self.personality_path.as_deref()) {
            self.engine.set_base_prompt(docs.combined());
        }
    }

    pub fn online(&self) -> std::sync::MutexGuard<'_, HashMap<String, usize>> {
        self.online.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// A running host. Call [`Host::stop`] to save partial replies before exiting.
pub struct Host {
    address: SocketAddr,
    state: Arc<HostState>,
    task: JoinHandle<()>,
    warming: JoinHandle<()>,
    /// Tells other devices where this host is. `None` when it is for this
    /// computer alone.
    answering: Option<Answering>,
    /// Released when dropped.
    _lock: File,
}

/// Whoever only looks whether a host runs holds the lock for a moment, and so
/// does a program that is just being started from this one.
async fn lock(data_dir: &Path) -> Result<File, HostError> {
    let path = data_dir.join(LOCK_FILE);
    let failed = |source| HostError::Io {
        path: path.clone(),
        source,
    };
    let file = File::create(&path).map_err(failed)?;
    let begun = Instant::now();
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(file),
            Err(TryLockError::WouldBlock) if begun.elapsed() < OTHERS_LOOKING => {
                tokio::time::sleep(OTHERS_LOOKING / 20).await;
            }
            Err(TryLockError::WouldBlock) => return Err(HostError::InUse(data_dir.to_owned())),
            Err(TryLockError::Error(source)) => return Err(failed(source)),
        }
    }
}

/// Opens the database this data folder is configured to use.
pub async fn open_configured_store(data_dir: &Path) -> Result<Arc<dyn Store>, HostError> {
    let config = HostConfig::load(data_dir)?;
    let secrets = load_secrets(data_dir)?;
    let secret = |name: &str| secret_from(&secrets, name);
    Ok(open_store(&config.storage, data_dir, &secret).await?)
}

/// Whether a host with these settings can start as far as dreams go.
pub fn check_dream(
    config: &HostConfig,
    secret: &dyn Fn(&str) -> Option<String>,
) -> Result<(), SlotError> {
    build_dreamer(config, secret).map(|_| ())
}

/// `None` when dreaming is off, or when there is no real model to do it.
fn build_dreamer(
    config: &HostConfig,
    secret: &dyn Fn(&str) -> Option<String>,
) -> Result<Option<Dreamer>, SlotError> {
    if !config.dream.enabled {
        return Ok(None);
    }
    let job = SideJob {
        slot: "dream",
        model: &config.dream.model,
        max_output_tokens: DREAM_OUTPUT_TOKENS,
    };
    let minutes = u64::from(config.dream.idle_minutes.max(1));
    Ok(
        build_side_model(&config.model, job, secret)?.map(|model| Dreamer {
            model,
            after: Duration::from_secs(minutes * 60),
        }),
    )
}

/// So that the first sentence does not wait for a model to load.
fn warm_up(state: &Arc<HostState>) -> JoinHandle<()> {
    let busy = state.admit(false).expect("主機啟動期間尚未開放更新");
    let transcriber = state.transcriber.clone();
    let memories = state.engine.memories().cloned();
    tokio::spawn(async move {
        let _busy = busy;
        if let Some(memories) = memories {
            memories.warm_up().await;
        }
        if let Some(transcriber) = transcriber {
            transcriber.warm_up().await;
        }
    })
}

impl Host {
    pub async fn start(options: HostOptions) -> Result<Self, HostError> {
        let HostOptions {
            data_dir,
            listen,
            owner_token,
            allowed_origins,
            personality,
        } = options;
        fs::create_dir_all(&data_dir).map_err(|source| HostError::Io {
            path: data_dir.clone(),
            source,
        })?;
        let lock = lock(&data_dir).await?;

        let config = HostConfig::load(&data_dir)?;
        let secrets = load_secrets(&data_dir)?;
        let secret = |name: &str| secret_from(&secrets, name);
        let transcriber = build_hearing(&config.hearing, &secret)?;
        let searcher = build_search(&config.search, &secret)?;
        let slots = build_slots(&config.model, &config.context, &config.memory, &secret)?;
        let original = load_personality(&data_dir, personality.as_deref())?;
        let settings = EngineSettings {
            system_prompt: crate::prompts::read(&data_dir, personality.as_deref())
                .map_or(original, |docs| docs.combined()),
            components: config.reply.components,
        };

        let store = open_store(&config.storage, &data_dir, &secret).await?;
        store.claim().await?;
        // Run once before the memory cache, Dream or any conversation starts.
        if let Err(error) = store
            .seed_knowledge(&loki_core::knowledge::game_groups())
            .await
        {
            store.release().await;
            return Err(error.into());
        }
        let unfinished = fail_unfinished(&*store).await?;
        if unfinished > 0 {
            tracing::info!(unfinished, "marked replies cut short by the last exit");
        }

        let inbox = Inbox::new(&data_dir).map_err(|source| HostError::Io {
            path: data_dir.clone(),
            source,
        })?;
        inbox.tidy(&*store).await;
        let stage = Arc::<AvatarStage>::default();
        let screens = Arc::<Screens>::default();
        let budget = crate::vram_budget::Budget::open(&data_dir, crate::vram_budget::Side::Server);
        let memories = slots.memory.map(|memory| {
            Arc::new(
                Memories::new(Arc::clone(&store), memory.embedder, memory.limit)
                    .with_background_budget(budget.clone()),
            )
        });
        if let Some(memories) = &memories {
            memories
                .set_remember_remarks(config.reply.remember_remarks)
                .await;
        }
        let key_names: Vec<_> = config
            .key_names()
            .into_iter()
            .chain(secrets.keys().cloned())
            .collect();
        let workshop = Workshop {
            memories: memories.as_ref(),
            stage: &stage,
            screens: &screens,
            commands: &config.commands,
            data_dir: &data_dir,
            inbox: inbox.folder(),
            eyes: build_eyes(&config.model, &secret)?,
            searcher,
            key_names: &key_names,
        };
        let failed = |message| SlotError {
            slot: "tools",
            message,
        };
        let tools = build_tools(&config.tools, &workshop).map_err(failed)?;
        let pictures = build_pictures(&config.tools).map_err(failed)?;
        let guard = build_guard(&config, &data_dir, &secret)?;
        let dreamer = build_dreamer(&config, &secret)?;
        let parts = Parts {
            store,
            model: slots.model,
            context: slots.context,
            tools,
            memories,
            guard,
            dreamer,
        };

        let address = listen.unwrap_or(config.server.listen);
        let listening = |source| HostError::Listen { address, source };
        let listener = TcpListener::bind(address).await.map_err(listening)?;
        let address = listener.local_addr().map_err(listening)?;

        let engine = Engine::new(parts, settings);
        crate::compression::initialize(&data_dir, &engine);
        if config.tools.enabled {
            crate::extensions::load(&data_dir, &engine);
        }
        let state = Arc::new(HostState {
            activity: Arc::default(),
            stress: crate::stress::Controller::default(),
            budget,
            settings_device: config.server.settings_device,
            embedded_restart: std::sync::OnceLock::new(),
            data_dir,
            settings_lock: tokio::sync::Mutex::new(()),
            personality_path: personality,
            downloads: Default::default(),
            engine,
            stage,
            screens,
            transcriber,
            transcribing: Semaphore::new(MAX_TRANSCRIBING),
            pictures,
            inbox,
            greeting: Semaphore::new(MAX_GREETING),
            host_name: gethostname::gethostname().to_string_lossy().into_owned(),
            owner_token,
            allowed_origins: APP_ORIGINS
                .map(str::to_owned)
                .into_iter()
                .chain(config.server.allowed_origins)
                .chain(allowed_origins)
                .collect(),
            online: Mutex::default(),
            stopping: CancellationToken::new(),
        });
        let _startup = state.admit(false).expect("主機啟動期間尚未開放更新");
        let router = Router::new()
            .route("/health", get(|| async { "ok" }))
            .route("/v1/ws", get(socket::upgrade))
            .with_state(Arc::clone(&state));
        let stopping = state.stopping.clone();
        let task = tokio::spawn(async move {
            let serving = axum::serve(listener, router)
                .with_graceful_shutdown(async move { stopping.cancelled().await });
            if let Err(error) = serving.await {
                tracing::error!(%error, "the host stopped serving");
            }
        });
        let warming = warm_up(&state);
        let answering = Answering::start(address, &state.host_name).await;
        tracing::info!(%address, "listening");
        Ok(Self {
            address,
            state,
            task,
            warming,
            answering,
            _lock: lock,
        })
    }

    /// An embedded host is restarted by its desktop shell, not the service CLI.
    pub fn forward_restart(&self, signal: Arc<tokio::sync::Notify>) {
        let _ = self.state.embedded_restart.set(signal);
    }

    pub fn address(&self) -> SocketAddr {
        self.address
    }

    pub fn stress(&self) -> &crate::stress::Controller {
        &self.state.stress
    }

    pub fn vram_budget(&self) -> Arc<crate::vram_budget::Budget> {
        Arc::clone(&self.state.budget)
    }

    pub async fn game_guide(&self, id: &str) -> loki_core::slots::GameGuide {
        crate::knowledge::screen(self.state.engine.store(), id).await
    }

    /// Nonblocking snapshot. Use [`Host::reserve_update`] for the final check.
    pub fn can_update(&self, quiet_for: Duration) -> bool {
        self.idle(quiet_for)
            .is_some_and(|_activity| self.state.engine.is_idle_for(quiet_for))
    }

    /// Irreversibly close admission if still idle. Call only immediately
    /// before exiting. A failed attempt leaves the current state unchanged.
    pub fn reserve_update(&self, quiet_for: Duration) -> bool {
        let Some(mut activity) = self.idle(quiet_for) else {
            return false;
        };
        // Keep request admission locked through the engine's final check.
        if !self.state.engine.reserve_update(quiet_for) {
            return false;
        }
        activity.reserved = true;
        true
    }

    fn idle(&self, quiet_for: Duration) -> Option<std::sync::MutexGuard<'_, Activity>> {
        let activity = self.state.activity.try_lock().ok()?;
        (!self.task.is_finished()
            && !self.state.stopping.is_cancelled()
            && !self.stress().active()
            && activity.idle_for(quiet_for))
        .then_some(activity)
    }

    pub async fn stop(self) {
        self.stress().cancel();
        self.warming.abort();
        if let Some(answering) = self.answering {
            answering.stop().await;
        }
        self.state.engine.shut_down().await;
        self.state.stopping.cancel();
        let abort = self.task.abort_handle();
        if tokio::time::timeout(Duration::from_secs(3), self.task)
            .await
            .is_err()
        {
            abort.abort();
        }
        if let Some(transcriber) = &self.state.transcriber {
            transcriber.rest().await;
        }
        if let Some(memories) = self.state.engine.memories() {
            memories.rest().await;
        }
        self.state.engine.store().release().await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures::{SinkExt, StreamExt};
    use loki_core::{Origin, store::NewTurn};
    use loki_protocol::{
        ClientEnvelope, ClientMessage, PROTOCOL_VERSION, ServerEnvelope, ServerMessage,
    };
    use tokio_tungstenite::{MaybeTlsStream, WebSocketStream, connect_async, tungstenite::Message};

    #[test]
    fn quiet_starts_after_the_last_pending_reply_even_on_disconnect() {
        let activity = Arc::<Mutex<Activity>>::default();
        let idle = |duration| activity.lock().unwrap().idle_for(duration);
        let quiet = Duration::from_secs(10);
        assert!(!idle(Duration::ZERO));
        drop(Busy::begin(&activity, false).unwrap());
        assert!(!idle(quiet));
        activity.lock().unwrap().quiet_since = Some(Instant::now() - quiet);
        assert!(idle(quiet));

        let first = Busy::begin(&activity, false).unwrap();
        let (send, replies) = tokio::sync::mpsc::unbounded_channel();
        assert!(send.send(Busy::begin(&activity, false).unwrap()).is_ok());
        drop(first);
        assert!(!idle(Duration::ZERO));
        drop(replies);
        assert!(idle(Duration::ZERO));
        assert!(!idle(quiet));
    }

    async fn ready_host() -> (tempfile::TempDir, Host) {
        let folder = tempfile::tempdir().unwrap();
        let mut host = Host::start(HostOptions {
            data_dir: folder.path().to_owned(),
            listen: Some(([127, 0, 0, 1], 0).into()),
            owner_token: Some("owner".into()),
            allowed_origins: vec![],
            personality: None,
        })
        .await
        .unwrap();
        (&mut host.warming).await.unwrap();
        (folder, host)
    }

    #[tokio::test]
    async fn host_checks_startup_contention_and_remote_work_without_subscribers() {
        let (_folder, host) = ready_host().await;
        assert!(!host.can_update(Duration::from_secs(60)));
        assert!(!host.reserve_update(Duration::from_secs(60)));
        assert!(host.can_update(Duration::ZERO));
        {
            let _lock = host.state.activity.lock().unwrap();
            assert!(!host.can_update(Duration::ZERO));
            assert!(!host.reserve_update(Duration::ZERO));
        }

        let engine = &host.state.engine;
        let chat = engine.create_conversation().await.unwrap();
        let turn = NewTurn {
            turn_id: "remote",
            conversation_id: &chat.id,
            text: "慢慢說",
            device: "遠端裝置",
        };
        engine.start_turn(&turn, Origin::Device).await.unwrap();
        assert!(!host.can_update(Duration::ZERO));
        assert!(!host.reserve_update(Duration::ZERO));
        assert!(host.state.admit(false).is_ok());
        host.stop().await;
    }

    async fn ask(
        socket: &mut WebSocketStream<MaybeTlsStream<tokio::net::TcpStream>>,
        message: ClientMessage,
    ) -> ServerMessage {
        let request = ClientEnvelope {
            v: PROTOCOL_VERSION,
            request_id: Some("test".into()),
            message,
        };
        let text = serde_json::to_string(&request).unwrap();
        socket.send(Message::Text(text.into())).await.unwrap();
        loop {
            if let Message::Text(text) = socket.next().await.unwrap().unwrap() {
                let reply: ServerEnvelope = serde_json::from_str(&text).unwrap();
                assert_eq!(reply.request_id, request.request_id);
                return reply.message;
            }
        }
    }

    #[tokio::test]
    async fn only_owner_and_admin_manage_server_vram_and_only_auto_looks_are_deferred() {
        use serde_json::json;
        let folder = tempfile::tempdir().unwrap();
        let store = open_configured_store(folder.path()).await.unwrap();
        let (manager, admin) = store.add_device("manager").await.unwrap();
        let (_, guest) = store.add_device("guest").await.unwrap();
        drop(store);
        crate::set_setting(folder.path(), "server.settings_device", &manager.id).unwrap();
        let host = Host::start(HostOptions {
            data_dir: folder.path().to_owned(),
            listen: Some(([127, 0, 0, 1], 0).into()),
            owner_token: Some("owner".into()),
            allowed_origins: vec![],
            personality: None,
        })
        .await
        .unwrap();
        let url = format!("ws://{}/v1/ws", host.address());
        let connect = async |token| {
            let (mut socket, _) = connect_async(url.as_str()).await.unwrap();
            let hello = ClientMessage::Hello {
                token,
                device_name: "測試".into(),
            };
            assert!(matches!(
                ask(&mut socket, hello).await,
                ServerMessage::Welcome { .. }
            ));
            socket
        };
        let mut guest = connect(guest).await;
        let mut owner = connect("owner".into()).await;
        let mut admin = connect(admin).await;
        let form = |action: &str, value| ClientMessage::SettingsForm {
            action: action.into(),
            value,
        };
        let save = form(
            "vram_budget",
            json!({"op":"save","previous":0,"reserve_mb":512}),
        );
        let read = form("vram_budget", json!({"op":"read"}));
        for denied in [read.clone(), save.clone()] {
            assert!(
                matches!(ask(&mut guest, denied).await, ServerMessage::Error { code, .. } if code == "forbidden")
            );
        }
        assert!(matches!(
            ask(&mut admin, save).await,
            ServerMessage::SettingsForm { .. }
        ));
        assert!(
            matches!(ask(&mut owner, read).await, ServerMessage::SettingsForm { value } if value["reserve_mb"] == 512)
        );
        assert!(!folder.path().join("vram-desktop.json").exists());

        // An invalid picture proves that a deferred look stops before decoding.
        let look = |service: Option<&str>| {
            form(
                "look",
                json!({"service":service,"picture":"!","model":"","game":true}),
            )
        };
        assert!(matches!(ask(&mut admin, look(Some("vision"))).await,
            ServerMessage::Error { code, message } if code == "busy" && message.contains("VRAM")));
        assert!(matches!(ask(&mut admin, look(None)).await,
            ServerMessage::Error { code, message } if code == "settings_failed" && message.contains("截圖")));
        host.stop().await;
    }

    #[tokio::test]
    async fn reservation_rechecks_activity_and_refuses_existing_and_new_sockets() {
        let (_folder, host) = ready_host().await;
        let url = format!("ws://{}/v1/ws", host.address());
        let (mut socket, _) = connect_async(url.as_str()).await.unwrap();
        let hello = ClientMessage::Hello {
            token: "owner".into(),
            device_name: "測試".into(),
        };
        assert!(matches!(
            ask(&mut socket, hello.clone()).await,
            ServerMessage::Welcome { .. }
        ));
        assert!(host.can_update(Duration::ZERO));
        let started = host.state.admit(false).unwrap().unwrap();
        assert!(!host.reserve_update(Duration::ZERO));
        drop(started);
        assert!(matches!(
            ask(&mut socket, ClientMessage::ScreenOffer).await,
            ServerMessage::Ok
        ));
        assert!(host.reserve_update(Duration::ZERO));
        assert!(!host.can_update(Duration::ZERO));
        assert!(!host.reserve_update(Duration::ZERO));
        assert!(!host.state.engine.is_idle_for(Duration::ZERO));
        assert!(matches!(
            host.state
                .engine
                .retry_turn("new", "old", "裝置", Origin::Device)
                .await,
            Err(loki_core::EngineError::Stopping)
        ));

        let busy = crate::socket::error("busy", "主機正在更新，請稍後再試。");
        assert_eq!(
            ask(&mut socket, ClientMessage::ConversationCreate).await,
            busy
        );
        assert_eq!(ask(&mut socket, ClientMessage::StatusGet).await, busy);
        assert!(
            host.state
                .engine
                .store()
                .conversations()
                .await
                .unwrap()
                .is_empty()
        );
        let (mut late, _) = connect_async(url.as_str()).await.unwrap();
        assert_eq!(ask(&mut late, hello).await, busy);
        host.stop().await;
    }
}
