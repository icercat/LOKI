//! Runs one command and everything it starts, and ends all of it together.

use std::{
    io,
    path::Path,
    process::{ExitStatus, Stdio},
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

use process_wrap::tokio::{ChildWrapper, CommandWrap, KillOnDrop};
use tokio::io::{AsyncRead, AsyncReadExt};

/// What is kept of the output: how it began, and more of how it ended.
const HEAD_BYTES: usize = 4 * 1024;
const TAIL_BYTES: usize = 12 * 1024;
/// A program left behind may hold the output open for ever.
const LAST_WORDS: Duration = Duration::from_millis(300);

#[cfg(windows)]
pub(super) const NAME: &str = "PowerShell on Windows";
#[cfg(target_os = "macos")]
pub(super) const NAME: &str = "sh on macOS";
#[cfg(not(any(windows, target_os = "macos")))]
pub(super) const NAME: &str = "sh on Linux";

pub(super) enum Ended {
    Exited(ExitStatus),
    TimedOut,
}

pub(super) struct Finished {
    pub ended: Ended,
    pub output: String,
}

#[derive(Default)]
struct Kept {
    head: Vec<u8>,
    tail: Vec<u8>,
    dropped: usize,
}

impl Kept {
    fn add(&mut self, bytes: &[u8]) {
        let room = HEAD_BYTES.saturating_sub(self.head.len()).min(bytes.len());
        self.head.extend_from_slice(&bytes[..room]);
        self.tail.extend_from_slice(&bytes[room..]);
        let extra = self.tail.len().saturating_sub(TAIL_BYTES);
        if extra > 0 {
            self.tail.drain(..extra);
            self.dropped += extra;
        }
    }

    fn text(&self) -> String {
        let read = |bytes| String::from_utf8_lossy(bytes).into_owned();
        if self.dropped == 0 {
            // Read as one, so a character on the border stays whole.
            return read(&[self.head.as_slice(), &self.tail].concat());
        }
        format!(
            "{}\n[{} bytes left out]\n{}",
            read(&self.head),
            self.dropped,
            read(&self.tail)
        )
    }
}

/// Dropped when the turn is stopped, which must take every process with it.
struct Family(Box<dyn ChildWrapper>);

impl Family {
    fn end(&mut self) {
        // Fails when nobody is left, which is what was wanted.
        let _ = self.0.start_kill();
    }
}

impl Drop for Family {
    fn drop(&mut self) {
        self.end();
    }
}

#[cfg(windows)]
fn shell(command: &str) -> CommandWrap {
    use process_wrap::tokio::{CreationFlags, JobObject};
    /// No console window flashes up behind the app.
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    /// Otherwise Chinese output comes in the system's old code page, and
    /// progress bars come as XML.
    const SETUP: &str = "[Console]::OutputEncoding = [Text.UTF8Encoding]::new($false); \
        $ProgressPreference = 'SilentlyContinue'\n";
    let mut wrap = CommandWrap::with_new("powershell.exe", |shell| {
        shell
            .args(["-NoLogo", "-NoProfile", "-NonInteractive", "-Command"])
            .arg(format!("{SETUP}{command}"));
    });
    wrap.wrap(CreationFlags(CREATE_NO_WINDOW)).wrap(JobObject);
    wrap
}

#[cfg(not(windows))]
fn shell(command: &str) -> CommandWrap {
    let mut wrap = CommandWrap::with_new("/bin/sh", |shell| {
        shell.args(["-c", command]);
    });
    wrap.wrap(process_wrap::tokio::ProcessGroup::leader());
    wrap
}

fn keep(
    mut source: impl AsyncRead + Unpin + Send + 'static,
    kept: Arc<Mutex<Kept>>,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let mut buffer = [0; 8 * 1024];
        while let Ok(read @ 1..) = source.read(&mut buffer).await {
            kept.lock()
                .unwrap_or_else(PoisonError::into_inner)
                .add(&buffer[..read]);
        }
    })
}

/// `hidden` names the environment variables a command must not see.
pub(super) async fn run(
    command: &str,
    folder: &Path,
    hidden: &[String],
    limit: Duration,
) -> io::Result<Finished> {
    let mut wrap = shell(command);
    wrap.wrap(KillOnDrop);
    let process = wrap.command_mut();
    process
        .current_dir(folder)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for (name, _) in std::env::vars_os() {
        let is_hidden = name.to_str().is_none_or(|name| {
            name.to_uppercase().starts_with("LOKI_")
                || hidden.iter().any(|other| other.eq_ignore_ascii_case(name))
        });
        if is_hidden {
            process.env_remove(name);
        }
    }

    let mut family = Family(wrap.spawn()?);
    let kept = Arc::new(Mutex::new(Kept::default()));
    let readers: Vec<_> = [
        family
            .0
            .stdout()
            .take()
            .map(|out| keep(out, Arc::clone(&kept))),
        family
            .0
            .stderr()
            .take()
            .map(|out| keep(out, Arc::clone(&kept))),
    ]
    .into_iter()
    .flatten()
    .collect();

    let ended = match tokio::time::timeout(limit, family.0.wait()).await {
        Ok(status) => Ended::Exited(status?),
        Err(_) => Ended::TimedOut,
    };
    let reading = async {
        for reader in readers {
            let _ = reader.await;
        }
    };
    if tokio::time::timeout(LAST_WORDS, reading).await.is_err() {
        tracing::debug!("a command left something running, which ends now");
    }
    family.end();
    let output = kept.lock().unwrap_or_else(PoisonError::into_inner).text();
    Ok(Finished { ended, output })
}
