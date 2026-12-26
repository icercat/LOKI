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

pub(crate) struct HostState {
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
    let transcriber = state.transcriber.clone();
    let memories = state.engine.memories().cloned();
    tokio::spawn(async move {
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
        let memories = slots.memory.map(|memory| {
            Arc::new(Memories::new(
                Arc::clone(&store),
                memory.embedder,
                memory.limit,
            ))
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
        if config.tools.enabled {
            crate::extensions::load(&data_dir, &engine);
        }
        let state = Arc::new(HostState {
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

    pub async fn stop(self) {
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
