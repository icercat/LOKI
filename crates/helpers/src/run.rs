//! Starts a helper when it is needed and ends it with Loki.

use std::{
    collections::HashMap,
    fs::File,
    net::TcpListener,
    process::Stdio,
    sync::{
        Arc, LazyLock, Mutex as Lock, PoisonError, Weak,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

use process_wrap::tokio::{ChildWrapper, CommandWrap, KillOnDrop};
use reqwest::Client;
use tokio::sync::Mutex;

use crate::{Helper, HelperError, Job, Store, default_folder};

/// Reading some gigabytes from a slow disk.
const LOADING: Duration = Duration::from_secs(300);
const ASK_AGAIN: Duration = Duration::from_millis(300);
const ANSWER: Duration = Duration::from_secs(2);
/// Below the ones that systems hand out to outgoing connections.
const PORTS: std::ops::Range<u16> = 21_000..31_000;
const REASON_CHARS: usize = 300;

/// A helper that may or may not run at the moment. It has an address either way.
pub struct Running {
    helper: Helper,
    store: Store,
    port: u16,
    key: String,
    client: Client,
    state: Mutex<Option<Started>>,
    starts: AtomicU64,
}

struct Started {
    child: Box<dyn ChildWrapper>,
    is_ready: bool,
    since: Instant,
    /// To tell one start from the next.
    number: u64,
}

/// The one helper for this job in this program. It ends when the last user
/// lets go of it.
pub fn running(job: Job) -> Result<Arc<Running>, HelperError> {
    static KNOWN: LazyLock<Lock<HashMap<Job, Weak<Running>>>> = LazyLock::new(Lock::default);
    let mut known = KNOWN.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(running) = known.get(&job).and_then(Weak::upgrade) {
        return Ok(running);
    }
    let helper = Helper::for_this_computer(job).ok_or(HelperError::Unsupported)?;
    let folder = default_folder().ok_or(HelperError::Unsupported)?;
    let running = Arc::new(Running::new(helper, Store::new(folder))?);
    known.insert(job, Arc::downgrade(&running));
    Ok(running)
}

fn free_port() -> Result<u16, HelperError> {
    let first = u16::try_from(uuid::Uuid::new_v4().as_u128() % PORTS.len() as u128).unwrap_or(0);
    (0..PORTS.len() as u16)
        .map(|step| PORTS.start + (first + step) % PORTS.len() as u16)
        .find(|port| TcpListener::bind(("127.0.0.1", *port)).is_ok())
        .ok_or_else(|| HelperError::Start("no free port".into()))
}

impl Running {
    pub fn new(helper: Helper, store: Store) -> Result<Self, HelperError> {
        Ok(Self {
            helper,
            store,
            port: free_port()?,
            key: uuid::Uuid::new_v4().simple().to_string(),
            client: Client::builder()
                .timeout(ANSWER)
                .no_proxy()
                .build()
                .map_err(|error| HelperError::Start(error.to_string()))?,
            state: Mutex::default(),
            starts: AtomicU64::new(0),
        })
    }

    pub fn base_url(&self) -> String {
        format!("http://127.0.0.1:{}/v1", self.port)
    }

    /// Only who has it may use the helper, not any page in a browser.
    pub fn key(&self) -> &str {
        &self.key
    }

    /// Starts it if it does not run, and waits until it can work.
    pub async fn ready(&self) -> Result<(), HelperError> {
        let health = format!("http://127.0.0.1:{}/health", self.port);
        let mut awaited = None;
        loop {
            // Not held while waiting, so that whoever gives up holds up nobody.
            let mut state = self.state.lock().await;
            let started = match state.as_mut() {
                Some(started) if awaited.is_none_or(|number| number == started.number) => started,
                None if awaited.is_none() => state.insert(self.start()?),
                // Somebody stopped it, or saw it fail. Everybody who waited
                // trying again would load the model once for each of them.
                _ => return Err(HelperError::Start(self.reason())),
            };
            awaited = Some(started.number);
            if let Ok(Some(_)) = started.child.try_wait() {
                let was_ready = started.is_ready;
                *state = None;
                if was_ready {
                    tracing::warn!(job = ?self.helper.job, "a helper ended and starts again");
                    awaited = None;
                    continue;
                }
                return Err(HelperError::Start(self.reason()));
            }
            if started.is_ready {
                return Ok(());
            }
            if started.since.elapsed() > LOADING {
                *state = None;
                return Err(HelperError::Start("it took too long".into()));
            }
            let answer = self.client.get(&health).send().await;
            if answer.is_ok_and(|answer| answer.status().is_success()) {
                tracing::info!(job = ?self.helper.job, took = ?started.since.elapsed(), "ready");
                started.is_ready = true;
                return Ok(());
            }
            drop(state);
            tokio::time::sleep(ASK_AGAIN).await;
        }
    }

    /// Ends it, for example because its files are about to go.
    pub async fn stop(&self) {
        if let Some(mut started) = self.state.lock().await.take()
            && let Err(error) = Box::into_pin(started.child.kill()).await
        {
            tracing::warn!(%error, "a helper did not end");
        }
    }

    fn log(&self) -> std::path::PathBuf {
        self.store
            .folder()
            .join(format!("{:?}.log", self.helper.job).to_lowercase())
    }

    /// The last thing it said.
    fn reason(&self) -> String {
        let log = std::fs::read(self.log()).unwrap_or_default();
        let log = String::from_utf8_lossy(&log);
        let from = log.char_indices().rev().nth(REASON_CHARS - 1);
        log[from.map_or(0, |(at, _)| at)..].trim().to_owned()
    }

    fn start(&self) -> Result<Started, HelperError> {
        if !self.store.is_installed(&self.helper) {
            return Err(HelperError::Missing);
        }
        let program = self
            .store
            .program(&self.helper)
            .ok_or(HelperError::Missing)?;
        // Whatever took the port meanwhile would be handed the key.
        TcpListener::bind(("127.0.0.1", self.port))
            .map_err(|error| HelperError::Start(format!("its port is taken: {error}")))?;
        let folder = self.store.folder();
        let arguments = self.helper.arguments.iter().map(|argument| {
            match argument
                .strip_prefix('{')
                .and_then(|name| name.strip_suffix('}'))
            {
                Some(name) => folder.join(name).into_os_string(),
                None => (*argument).into(),
            }
        });
        let log = File::create(self.log())?;
        let errors = log.try_clone()?;
        let mut wrap = CommandWrap::with_new(&program, |command| {
            command
                .args(arguments)
                .args(["--host", "127.0.0.1", "--port", &self.port.to_string()])
                .env(self.helper.key_name, &self.key)
                .current_dir(program.parent().unwrap_or(folder))
                .stdin(Stdio::null())
                .stdout(log)
                .stderr(errors);
        });
        #[cfg(windows)]
        wrap.wrap(process_wrap::tokio::CreationFlags(0x0800_0000)) // CREATE_NO_WINDOW
            .wrap(process_wrap::tokio::JobObject);
        #[cfg(unix)]
        wrap.wrap(process_wrap::tokio::ProcessGroup::leader());
        wrap.wrap(KillOnDrop);
        let child = wrap
            .spawn()
            .map_err(|error| HelperError::Start(error.to_string()))?;
        Ok(Started {
            child,
            is_ready: false,
            since: Instant::now(),
            number: self.starts.fetch_add(1, Ordering::Relaxed),
        })
    }
}
