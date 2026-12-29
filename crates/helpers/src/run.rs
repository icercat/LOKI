//! Starts a helper when it is needed and ends it with Loki.

use std::{
    collections::HashMap,
    fs::File,
    net::TcpListener,
    process::Stdio,
    sync::{
        Arc, LazyLock, Mutex as Lock, PoisonError, Weak,
        atomic::{AtomicU64, AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

use process_wrap::tokio::{ChildWrapper, CommandWrap, KillOnDrop};
use reqwest::Client;
use tokio::{runtime::Handle, sync::Mutex};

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
    shared: Arc<Shared>,
}

/// Pins keep the service alive without counting as ordinary users of
/// `Arc<Running>`. The vision idle timer checks that count before calling stop.
#[must_use = "dropping the guard releases this helper pin"]
pub struct PinGuard {
    shared: Arc<Shared>,
    runtime: Handle,
    /// The process generation created during this particular pin acquisition.
    started: Option<u64>,
}

struct Shared {
    helper: Helper,
    store: Store,
    port: u16,
    key: String,
    client: Client,
    state: Arc<Mutex<Option<Started>>>,
    pins: AtomicUsize,
    starts: AtomicU64,
}

struct Started {
    child: Box<dyn ChildWrapper>,
    is_ready: bool,
    since: Instant,
    /// To tell one start from the next.
    number: u64,
    /// Only a pin needs this child, or its ordinary idle timer has expired.
    stop_on_release: bool,
}

#[derive(Default)]
struct Entry {
    user: Weak<Running>,
    shared: Weak<Shared>,
}

impl Entry {
    fn get(
        &mut self,
        create: impl FnOnce() -> Result<Running, HelperError>,
    ) -> Result<Arc<Running>, HelperError> {
        if let Some(user) = self.user.upgrade() {
            return Ok(user);
        }
        // A stress test may be the only remaining owner of the process.
        let user = Arc::new(match self.shared.upgrade() {
            Some(shared) => Running { shared },
            None => create()?,
        });
        self.user = Arc::downgrade(&user);
        self.shared = Arc::downgrade(&user.shared);
        Ok(user)
    }
}

/// The one helper for this job in this program. It ends when the last user
/// lets go of it.
pub fn running(job: Job) -> Result<Arc<Running>, HelperError> {
    static KNOWN: LazyLock<Lock<HashMap<Job, Entry>>> = LazyLock::new(Lock::default);
    let mut known = KNOWN.lock().unwrap_or_else(PoisonError::into_inner);
    known.entry(job).or_default().get(|| {
        let helper = Helper::for_this_computer(job).ok_or(HelperError::Unsupported)?;
        let folder = default_folder().ok_or(HelperError::Unsupported)?;
        Running::new(helper, Store::new(folder))
    })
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
        let shared = Shared {
            helper,
            store,
            port: free_port()?,
            key: uuid::Uuid::new_v4().simple().to_string(),
            client: Client::builder()
                .timeout(ANSWER)
                .no_proxy()
                .build()
                .map_err(|error| HelperError::Start(error.to_string()))?,
            state: Arc::default(),
            pins: AtomicUsize::new(0),
            starts: AtomicU64::new(0),
        };
        Ok(Self {
            shared: Arc::new(shared),
        })
    }

    pub fn base_url(&self) -> String {
        format!("http://127.0.0.1:{}/v1", self.shared.port)
    }

    /// Only who has it may use the helper, not any page in a browser.
    pub fn key(&self) -> &str {
        &self.shared.key
    }

    /// Starts it if it does not run, and waits until it can work.
    pub async fn ready(&self) -> Result<(), HelperError> {
        self.shared.ready(false).await.map(|_| ())
    }

    /// Protect the child before starting it. Dropping the future while it
    /// loads releases the reservation just like dropping a successful guard.
    pub async fn pin(&self) -> Result<PinGuard, HelperError> {
        let mut guard = self.reserve().await;
        guard.started = guard.shared.ready(true).await?;
        Ok(guard)
    }

    async fn reserve(&self) -> PinGuard {
        let runtime = Handle::current();
        // A stop either completes before this point or sees the pin.
        let _state = self.shared.state.lock().await;
        self.shared.pins.fetch_add(1, Ordering::AcqRel);
        PinGuard {
            shared: Arc::clone(&self.shared),
            runtime,
            started: None,
        }
    }

    /// Includes pending loads. Callers removing files must reject a pinned job.
    pub fn is_pinned(&self) -> bool {
        self.shared.pins.load(Ordering::Acquire) != 0
    }

    /// While pinned, defer the stop until the last pin leaves. A subsequent
    /// ordinary ready call takes ownership and supersedes that stop.
    pub async fn stop(&self) {
        let mut state = self.shared.state.lock().await;
        if self.is_pinned() {
            if let Some(started) = state.as_mut() {
                started.stop_on_release = true;
            }
            return;
        }
        if let Some(started) = state.take() {
            started.stop().await;
        }
    }
}

impl PinGuard {
    /// Recheck the child and restart it if it exited, preserving any idle stop.
    pub async fn ready(&self) -> Result<(), HelperError> {
        self.shared.ready(true).await.map(|_| ())
    }

    /// True only for the original live process started by this pin. A warm
    /// helper, a concurrent joiner or a later restart has no cold-start delta.
    pub async fn started_for_test(&self) -> bool {
        let Some(number) = self.started else {
            return false;
        };
        self.shared
            .live_child()
            .await
            .is_some_and(|(current, _)| current == number)
    }

    /// The live, ready helper's own PID. Never starts a process.
    pub async fn process_id(&self) -> Option<u32> {
        self.shared.live_child().await.map(|(_, pid)| pid)
    }

    /// Only NVML compute memory attributed to this exact live child, in MiB.
    /// Do not hold the lifecycle lock while the driver is being queried.
    pub async fn process_vram_mb(&self) -> Option<u32> {
        let child = self.shared.live_child().await?;
        let pid = child.1;
        let mb = tokio::task::spawn_blocking(move || crate::vram::process_vram_mb(pid))
            .await
            .ok()??;
        (self.shared.live_child().await? == child).then_some(mb)
    }
}

impl Drop for PinGuard {
    fn drop(&mut self) {
        if self.shared.pins.fetch_sub(1, Ordering::AcqRel) != 1 {
            return;
        }
        let shared = Arc::clone(&self.shared);
        // Claim an unneeded child synchronously when possible, even when the
        // guard is dropped outside Tokio. KillOnDrop also covers runtime exit.
        match Arc::clone(&shared.state).try_lock_owned() {
            Ok(mut state) => {
                if let Some(started) = shared.retire(&mut state) {
                    self.runtime.spawn(async move {
                        started.stop().await;
                        // A new ready must wait until the old port is free.
                        drop(state);
                        drop(shared);
                    });
                }
            }
            Err(_) => {
                // A concurrent ordinary request can have adopted this process,
                // or a new pin may have arrived before we obtain the lock.
                self.runtime.spawn(async move {
                    let mut state = shared.state.lock().await;
                    if let Some(started) = shared.retire(&mut state) {
                        started.stop().await;
                    }
                });
            }
        }
    }
}

impl Started {
    async fn stop(mut self) {
        if let Err(error) = Box::into_pin(self.child.kill()).await {
            tracing::warn!(%error, "a helper did not end");
        }
    }
}

impl Shared {
    fn retire(&self, state: &mut Option<Started>) -> Option<Started> {
        state.take_if(|child| child.stop_on_release && self.pins.load(Ordering::Acquire) == 0)
    }

    async fn live_child(&self) -> Option<(u64, u32)> {
        let mut state = self.state.lock().await;
        let started = state.as_mut()?;
        if !started.is_ready || started.child.try_wait().ok()?.is_some() {
            return None;
        }
        Some((started.number, started.child.id()?))
    }

    async fn ready(&self, pinned: bool) -> Result<Option<u64>, HelperError> {
        self.ready_with(pinned, || self.start(pinned)).await
    }

    async fn ready_with(
        &self,
        pinned: bool,
        start: impl Fn() -> Result<Started, HelperError>,
    ) -> Result<Option<u64>, HelperError> {
        let health = format!("http://127.0.0.1:{}/health", self.port);
        let mut awaited = None;
        let mut started_here = None;
        loop {
            // Not held while waiting, so that whoever gives up holds up nobody.
            let mut state = self.state.lock().await;
            let started = match state.as_mut() {
                Some(started) if awaited.is_none_or(|number| number == started.number) => started,
                None if awaited.is_none() => {
                    let child = start()?;
                    started_here = Some(child.number);
                    state.insert(child)
                }
                // Somebody stopped it, or saw it fail. Everybody who waited
                // trying again would load the model once for each of them.
                _ => return Err(HelperError::Start(self.reason())),
            };
            // Pin refreshes are probes. Only real use cancels a deferred stop.
            if !pinned && awaited.is_none() {
                started.stop_on_release = false;
            }
            awaited = Some(started.number);
            if let Ok(Some(_)) = started.child.try_wait() {
                let was_ready = started.is_ready;
                *state = None;
                if was_ready {
                    tracing::warn!(job = ?self.helper.job, "a helper ended and starts again");
                    awaited = None;
                    started_here = None;
                    continue;
                }
                return Err(HelperError::Start(self.reason()));
            }
            if started.is_ready {
                return Ok(started_here);
            }
            if started.since.elapsed() > LOADING {
                *state = None;
                return Err(HelperError::Start("it took too long".into()));
            }
            let answer = self.client.get(&health).send().await;
            if answer.is_ok_and(|answer| answer.status().is_success()) {
                tracing::info!(job = ?self.helper.job, took = ?started.since.elapsed(), "ready");
                started.is_ready = true;
                return Ok(started_here);
            }
            drop(state);
            tokio::time::sleep(ASK_AGAIN).await;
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

    fn start(&self, pinned: bool) -> Result<Started, HelperError> {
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
            stop_on_release: pinned,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{io, process::ExitStatus};

    #[derive(Debug)]
    struct FakeChild;

    impl ChildWrapper for FakeChild {
        fn inner(&self) -> &dyn ChildWrapper {
            self
        }
        fn inner_mut(&mut self) -> &mut dyn ChildWrapper {
            self
        }
        fn into_inner(self: Box<Self>) -> Box<dyn ChildWrapper> {
            self
        }
        fn id(&self) -> Option<u32> {
            Some(123)
        }
        fn try_wait(&mut self) -> io::Result<Option<ExitStatus>> {
            Ok(None)
        }
        fn kill(&mut self) -> Box<dyn Future<Output = io::Result<()>> + Send + '_> {
            Box::new(std::future::ready(Ok(())))
        }
    }

    fn child(number: u64, stop_on_release: bool) -> Started {
        Started {
            child: Box::new(FakeChild),
            is_ready: true,
            since: Instant::now(),
            number,
            stop_on_release,
        }
    }

    fn helper() -> Running {
        let helper = Helper {
            job: Job::Voice,
            sources: vec![],
            folder: "missing",
            program: "unused",
            arguments: &[],
            key_name: "UNUSED",
            vram_mb: 0,
        };
        let dir = tempfile::tempdir().unwrap();
        Running::new(helper, Store::new(dir.path().to_owned())).unwrap()
    }

    #[tokio::test]
    async fn cold_start_belongs_to_one_pin_and_one_generation() {
        fn send_sync<T: Send + Sync>() {}
        send_sync::<PinGuard>();
        let helper = helper();
        let mut first = helper.reserve().await;
        assert!(helper.is_pinned());
        assert_eq!(first.process_id().await, None);
        first.started = helper
            .shared
            .ready_with(true, || Ok(child(1, true)))
            .await
            .unwrap();
        let second = helper.pin().await.unwrap();
        assert!(first.started_for_test().await);
        assert!(!second.started_for_test().await);
        assert_eq!(second.process_id().await, Some(123));
        *helper.shared.state.lock().await = Some(child(2, true));
        assert!(!first.started_for_test().await);
        drop(first);
        assert!(helper.is_pinned());
        second.ready().await.unwrap();
        drop(second);
        assert!(!helper.is_pinned());
        assert!(helper.shared.state.lock().await.is_none());
    }

    #[tokio::test]
    async fn warm_child_survives_until_an_idle_stop_without_new_use() {
        let mut entry = Entry::default();
        let owner = entry.get(|| Ok(helper())).unwrap();
        *owner.shared.state.lock().await = Some(child(1, false));
        let pin = owner.pin().await.unwrap();
        assert_eq!(Arc::strong_count(&owner), 1);
        assert!(!pin.started_for_test().await);
        drop(pin);
        assert!(owner.shared.state.lock().await.is_some());
        let pin = owner.pin().await.unwrap();
        owner.stop().await;
        drop(owner);
        let user = entry.get(|| panic!("started a second helper")).unwrap();
        assert!(user.is_pinned());
        user.ready().await.unwrap();
        drop(pin);
        assert!(user.shared.state.lock().await.is_some());
        let pin = user.pin().await.unwrap();
        user.stop().await;
        pin.ready().await.unwrap();
        drop(pin);
        assert!(user.shared.state.lock().await.is_none());
    }

    #[tokio::test]
    async fn failed_and_cancelled_acquisitions_release_their_reservations() {
        let helper = helper();
        assert!(matches!(helper.pin().await, Err(HelperError::Missing)));
        assert!(!helper.is_pinned());
        let loading = async {
            let _guard = helper.reserve().await;
            let mut started = child(1, true);
            started.is_ready = false;
            *helper.shared.state.lock().await = Some(started);
            std::future::pending::<()>().await;
        };
        let mut loading = Box::pin(loading);
        assert!(futures::poll!(&mut loading).is_pending());
        assert!(helper.is_pinned());
        drop(loading);
        assert!(!helper.is_pinned());
        assert!(helper.shared.state.lock().await.is_none());
    }
}
