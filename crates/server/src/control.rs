//! Lets another program on this computer see, restart and stop a running host.
//! It goes through files in the data folder, so it takes no rights beyond
//! those of the owner of that folder and works the same on every system.

use std::{
    fs::{self, File, TryLockError},
    io,
    net::{IpAddr, Ipv4Addr, SocketAddr},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use serde::{Deserialize, Serialize};

use crate::{
    config::{CONFIG_FILE, ConfigError, SECRETS_FILE, write_whole},
    host::{HostError, LOCK_FILE as HOST_LOCK_FILE},
};

/// Held for as long as the program runs. The lock of the host inside it comes
/// and goes with every restart.
const LOCK_FILE: &str = "server.lock";
const REQUEST_FILE: &str = "server.request";
const STATE_FILE: &str = "server.json";
const LOOK_AGAIN: Duration = Duration::from_secs(1);
/// Whoever only looks holds a lock for a moment too.
const LOOKING: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Restart,
    Stop,
}

#[derive(Debug, Serialize, Deserialize)]
struct Request {
    id: String,
    action: Action,
}

/// What a host without a window says about itself.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ServerState {
    /// `None` while it does not serve.
    pub address: Option<SocketAddr>,
    /// Why the last start did not happen.
    pub problem: Option<String>,
    /// The last request that is done with.
    answered: Option<String>,
}

/// Who uses a data folder at the moment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Presence {
    /// Nobody. The problem is what ended the last start, if anything did.
    Nobody {
        problem: Option<String>,
    },
    Server(ServerState),
    /// A host inside another program, such as the desktop app. It takes no requests.
    App,
}

/// Whether some program holds this lock. Never makes the file.
fn is_held(path: &Path) -> bool {
    let file = File::options().read(true).write(true).open(path);
    file.is_ok_and(|file| matches!(file.try_lock(), Err(TryLockError::WouldBlock)))
}

fn read_state(data_dir: &Path) -> ServerState {
    let text = fs::read_to_string(data_dir.join(STATE_FILE)).unwrap_or_default();
    serde_json::from_str(&text).unwrap_or_default()
}

/// Leaves no trace in a folder that nobody has used yet.
pub fn presence(data_dir: &Path) -> Presence {
    if is_held(&data_dir.join(LOCK_FILE)) {
        Presence::Server(read_state(data_dir))
    } else if is_held(&data_dir.join(HOST_LOCK_FILE)) {
        Presence::App
    } else {
        Presence::Nobody {
            problem: read_state(data_dir).problem,
        }
    }
}

/// Whether the running server goes by settings from before a change.
pub fn is_outdated(data_dir: &Path) -> bool {
    let written = |name: &str| fs::metadata(data_dir.join(name))?.modified();
    let Ok(started) = written(STATE_FILE) else {
        return false;
    };
    let is_newer = |name: &str| written(name).is_ok_and(|changed| changed > started);
    is_newer(CONFIG_FILE) || is_newer(SECRETS_FILE) || read_state(data_dir).problem.is_some()
}

/// A lock that ends with the program that took it.
pub struct OnlyOne {
    _lock: File,
}

impl OnlyOne {
    /// `None` when another program has it.
    pub fn take(path: &Path) -> io::Result<Option<Self>> {
        let file = File::options()
            .create(true)
            .write(true)
            .truncate(false)
            .open(path)?;
        let begun = Instant::now();
        loop {
            match file.try_lock() {
                Ok(()) => return Ok(Some(Self { _lock: file })),
                Err(TryLockError::WouldBlock) if begun.elapsed() < LOOKING => {
                    std::thread::sleep(LOOKING / 20);
                }
                Err(TryLockError::WouldBlock) => return Ok(None),
                Err(TryLockError::Error(error)) => return Err(error),
            }
        }
    }

    pub fn is_taken(path: &Path) -> bool {
        is_held(path)
    }
}

/// The side of the host that is asked.
pub struct Control {
    data_dir: PathBuf,
    pending: Option<String>,
    answered: Option<String>,
    _only: OnlyOne,
}

impl Control {
    /// Requests from before are for a host that is gone.
    pub fn take(data_dir: &Path) -> Result<Self, HostError> {
        let path = data_dir.join(LOCK_FILE);
        let only = OnlyOne::take(&path)
            .map_err(|source| HostError::Io { path, source })?
            .ok_or_else(|| HostError::InUse(data_dir.to_owned()))?;
        let control = Self {
            data_dir: data_dir.to_owned(),
            pending: None,
            answered: None,
            _only: only,
        };
        control.forget_requests()?;
        control.write(&ServerState::default())?;
        Ok(control)
    }

    fn forget_requests(&self) -> Result<(), HostError> {
        let path = self.data_dir.join(REQUEST_FILE);
        match fs::remove_file(&path) {
            Err(source) if source.kind() != io::ErrorKind::NotFound => {
                Err(HostError::Io { path, source })
            }
            _ => Ok(()),
        }
    }

    fn write(&self, state: &ServerState) -> Result<(), ConfigError> {
        let text = serde_json::to_string(state).unwrap_or_default();
        write_whole(&self.data_dir.join(STATE_FILE), &text, false)
    }

    /// Waits until somebody asks for something.
    pub async fn next(&mut self) -> Action {
        loop {
            if let Some(request) = self.request() {
                self.pending = Some(request.id);
                return request.action;
            }
            tokio::time::sleep(LOOK_AGAIN).await;
        }
    }

    /// One that cannot be taken away would come back every second.
    fn request(&self) -> Option<Request> {
        let path = self.data_dir.join(REQUEST_FILE);
        let text = fs::read_to_string(&path).ok()?;
        if let Err(error) = fs::remove_file(&path) {
            tracing::warn!(%error, "a request is ignored");
            return None;
        }
        serde_json::from_str(&text)
            .inspect_err(|error| tracing::warn!(%error, "a request is ignored"))
            .ok()
    }

    /// Says how things stand, which also answers whoever asked.
    pub fn report(&mut self, address: Option<SocketAddr>, problem: Option<String>) {
        self.answered = self.pending.take().or(self.answered.take());
        let state = ServerState {
            address,
            problem,
            answered: self.answered.clone(),
        };
        if let Err(error) = self.write(&state) {
            tracing::warn!(%error, "cannot say how things stand");
        }
    }
}

/// A request on its way.
#[derive(Debug)]
pub struct Ticket {
    id: String,
    action: Action,
}

impl Ticket {
    /// `None` while the host is still at it.
    pub fn outcome(&self, data_dir: &Path) -> Option<Result<(), String>> {
        let state = match presence(data_dir) {
            Presence::Server(state) => state,
            _ if self.action == Action::Stop => return Some(Ok(())),
            _ => return Some(Err("it ended instead of starting again".into())),
        };
        let is_done = self.action == Action::Restart && state.answered.as_ref() == Some(&self.id);
        is_done.then(|| state.problem.map_or(Ok(()), Err))
    }

    /// Longer than any host needs to say goodbye and start again.
    pub fn wait(&self, data_dir: &Path, at_most: Duration) -> Result<(), String> {
        let begun = Instant::now();
        loop {
            if let Some(outcome) = self.outcome(data_dir) {
                return outcome;
            }
            if begun.elapsed() > at_most {
                return Err("it does not answer".into());
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

/// Asks the host that runs with this data folder. It looks once a second.
pub fn ask(data_dir: &Path, action: Action) -> Result<Ticket, ConfigError> {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    let request = Request {
        id: format!("{}-{}", std::process::id(), now.as_nanos()),
        action,
    };
    let text = serde_json::to_string(&request).unwrap_or_default();
    write_whole(&data_dir.join(REQUEST_FILE), &text, false)?;
    Ok(Ticket {
        id: request.id,
        action,
    })
}

/// Where devices find a host that listens here, as people type it in.
pub fn address_for_devices(listen: SocketAddr, network: Option<IpAddr>) -> SocketAddr {
    let ip = match listen.ip() {
        ip if !ip.is_unspecified() => ip,
        _ => network.unwrap_or(Ipv4Addr::LOCALHOST.into()),
    };
    SocketAddr::new(ip, listen.port())
}

/// Held by the icon in the taskbar of Windows.
pub const TRAY_LOCK_FILE: &str = "tray.lock";
const TRAY_REQUEST_FILE: &str = "tray.close";

/// Its program is about to be replaced or deleted. It looks every second.
pub fn ask_tray_to_close(data_dir: &Path) -> Result<(), ConfigError> {
    write_whole(&data_dir.join(TRAY_REQUEST_FILE), "", false)
}

/// Whether somebody asked since the last time.
pub fn is_tray_to_close(data_dir: &Path) -> bool {
    fs::remove_file(data_dir.join(TRAY_REQUEST_FILE)).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    const LONG: Duration = Duration::from_secs(10);

    #[tokio::test]
    async fn a_request_is_answered_once_and_an_old_one_never() {
        let folder = tempfile::tempdir().unwrap();
        let folder = folder.path();
        ask(folder, Action::Stop).unwrap();
        let mut control = Control::take(folder).unwrap();
        let waited = tokio::time::timeout(Duration::from_millis(50), control.next()).await;
        assert!(waited.is_err(), "nobody asked this host");

        let ticket = ask(folder, Action::Restart).unwrap();
        assert_eq!(ticket.outcome(folder), None);
        assert_eq!(control.next().await, Action::Restart);
        let address = "127.0.0.1:1".parse().ok();
        control.report(address, Some("bad".into()));
        assert_eq!(ticket.wait(folder, LONG), Err("bad".into()));

        let again = ask(folder, Action::Restart).unwrap();
        assert_eq!(again.outcome(folder), None, "that was the other one");
        control.next().await;
        control.report(address, None);
        assert_eq!(again.outcome(folder), Some(Ok(())));
        assert!(matches!(presence(folder), Presence::Server(state) if state.address == address));
    }

    #[tokio::test]
    async fn stopping_is_done_when_the_program_is_gone() {
        let folder = tempfile::tempdir().unwrap();
        let folder = folder.path();
        let mut control = Control::take(folder).unwrap();
        let ticket = ask(folder, Action::Stop).unwrap();
        assert_eq!(control.next().await, Action::Stop);
        assert_eq!(ticket.outcome(folder), None);
        control.report(None, None);
        drop(control);
        assert_eq!(ticket.outcome(folder), Some(Ok(())));
        assert_eq!(presence(folder), Presence::Nobody { problem: None });
    }

    #[test]
    fn only_one_program_serves_a_folder() {
        let folder = tempfile::tempdir().unwrap();
        let first = Control::take(folder.path()).unwrap();
        let second = Control::take(folder.path());
        assert!(matches!(second, Err(HostError::InUse(_))));
        drop(first);
        assert!(Control::take(folder.path()).is_ok());
    }

    #[test]
    fn looking_leaves_no_trace() {
        let folder = tempfile::tempdir().unwrap();
        assert_eq!(presence(folder.path()), Presence::Nobody { problem: None });
        assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 0);
    }

    #[test]
    fn a_change_waits_for_the_next_start() {
        let folder = tempfile::tempdir().unwrap();
        let mut control = Control::take(folder.path()).unwrap();
        control.report(None, None);
        assert!(!is_outdated(folder.path()));
        std::thread::sleep(Duration::from_millis(20));
        fs::write(folder.path().join(CONFIG_FILE), "").unwrap();
        assert!(is_outdated(folder.path()));
        std::thread::sleep(Duration::from_millis(20));
        control.report(None, None);
        assert!(!is_outdated(folder.path()));
    }

    #[test]
    fn devices_get_an_address_they_can_use() {
        let network = "192.168.1.5".parse().ok();
        let of = |listen: &str, network| {
            address_for_devices(listen.parse().unwrap(), network).to_string()
        };
        assert_eq!(of("0.0.0.0:25654", network), "192.168.1.5:25654");
        assert_eq!(of("0.0.0.0:25654", None), "127.0.0.1:25654");
        assert_eq!(of("10.0.0.2:1", network), "10.0.0.2:1");
    }

    #[test]
    fn the_tray_is_told_once() {
        let folder = tempfile::tempdir().unwrap();
        assert!(!is_tray_to_close(folder.path()));
        ask_tray_to_close(folder.path()).unwrap();
        assert!(is_tray_to_close(folder.path()) && !is_tray_to_close(folder.path()));
    }

    #[test]
    fn a_broken_request_is_dropped() {
        let folder = tempfile::tempdir().unwrap();
        let control = Control::take(folder.path()).unwrap();
        let path = folder.path().join(REQUEST_FILE);
        fs::write(&path, "{").unwrap();
        assert!(control.request().is_none());
        assert!(!path.exists());
    }
}
