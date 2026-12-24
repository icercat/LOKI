//! The text in PDF and Office files.

mod office;
mod pdf;

use std::{
    collections::HashSet,
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{Arc, LazyLock, Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};

use sha2::{Digest, Sha256};
use tokio::sync::{Semaphore, oneshot};

use super::text::Text;

/// Readers look at the clock and leave out what comes after this.
const ENOUGH: Duration = Duration::from_secs(30);
/// Past this a parser hangs somewhere it does not look at the clock.
const LIMIT: Duration = Duration::from_secs(45);
/// A thread cannot be ended from outside, so this many may hang.
const MOST_STUCK: usize = 3;
/// Broken files can be nested deeply, and running out would end all of Loki.
const STACK_BYTES: usize = 64 * 1024 * 1024;
/// What is kept of one document.
const MAX_TEXT_BYTES: usize = 8 * 1024 * 1024;

const PDF_MARK: &[u8] = b"%PDF-";
const ZIP_MARK: &[u8] = b"PK\x03\x04";
/// Word, Excel and PowerPoint before 2007, and newer files with a password.
const OLD_OFFICE_MARK: &[u8] = b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1";
const PICTURE_MARKS: [&[u8]; 3] = [b"\x89PNG", b"\xff\xd8\xff", b"GIF8"];
const WEBP: (&[u8], &[u8]) = (b"RIFF", b"WEBP");

static DESK: LazyLock<Desk> = LazyLock::new(|| Desk::new(LIMIT));

/// Where documents are read, one at a time.
struct Desk {
    limit: Duration,
    turn: Semaphore,
    /// Held by each thread until it ends, however long that takes.
    threads: Arc<Semaphore>,
    /// Would hang again, so nobody starts them a second time.
    stuck: Mutex<HashSet<Mark>>,
}

/// Tells one content from another.
type Mark = [u8; 32];

fn is_pdf(bytes: &[u8]) -> bool {
    // Some programs write a little before the mark.
    let start = &bytes[..bytes.len().min(1_024)];
    bytes.starts_with(PDF_MARK)
        || (start.windows(PDF_MARK.len()).any(|part| part == PDF_MARK)
            && std::str::from_utf8(bytes).is_err())
}

fn is_picture(bytes: &[u8]) -> bool {
    PICTURE_MARKS.iter().any(|mark| bytes.starts_with(mark))
        || (bytes.starts_with(WEBP.0) && bytes.get(8..12) == Some(WEBP.1))
}

/// Whether it takes a parser that is better left on its own.
pub(super) fn is_document(bytes: &[u8]) -> bool {
    is_pdf(bytes) || bytes.starts_with(ZIP_MARK)
}

pub(super) fn read(bytes: Vec<u8>) -> Result<String, String> {
    let until = Instant::now() + ENOUGH;
    if is_pdf(&bytes) {
        return pdf::read(bytes, until);
    }
    if bytes.starts_with(ZIP_MARK) {
        return office::read(&bytes, until);
    }
    if bytes.starts_with(OLD_OFFICE_MARK) {
        return Err(
            "this is an old Office file or has a password. Ask the user to save it as .docx, \
             .xlsx or .pptx without one"
                .into(),
        );
    }
    if is_picture(&bytes) {
        return Err("this is a picture. If you have look_at_picture, use that".into());
    }
    Text::read(&bytes)
        .map(|text| text.body)
        .ok_or_else(|| "this is not a text file".into())
}

impl Desk {
    fn new(limit: Duration) -> Self {
        Self {
            limit,
            turn: Semaphore::new(1),
            threads: Arc::new(Semaphore::new(MOST_STUCK)),
            stuck: Mutex::default(),
        }
    }

    fn stuck(&self) -> MutexGuard<'_, HashSet<Mark>> {
        self.stuck.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Runs apart, because a parser may give up on a broken file in any way
    /// there is. One that hangs is left behind, and the next can go on.
    async fn read(
        &self,
        bytes: Vec<u8>,
        reader: fn(Vec<u8>) -> Result<String, String>,
    ) -> Result<String, String> {
        const TOO_LONG: &str = "this file takes too long to read";
        let mark: Mark = Sha256::digest(&bytes).into();
        if self.stuck().contains(&mark) {
            return Err(TOO_LONG.into());
        }
        let turn = tokio::time::timeout(self.limit, self.turn.acquire());
        let Ok(Ok(_turn)) = turn.await else {
            return Err("another document is still being read. Try again later".into());
        };
        let Ok(place) = Arc::clone(&self.threads).try_acquire_owned() else {
            return Err(
                "several documents hang and keep others from being read. Tell the user \
                        that Loki has to be started again before it can read PDF and Office \
                        files"
                    .into(),
            );
        };
        let (done, result) = oneshot::channel();
        std::thread::Builder::new()
            .name("reading a document".into())
            .stack_size(STACK_BYTES)
            .spawn(move || {
                let _place = place;
                let _ = done.send(catch_unwind(AssertUnwindSafe(|| reader(bytes))));
            })
            .map_err(|error| error.to_string())?;
        match tokio::time::timeout(self.limit, result).await {
            Ok(Ok(Ok(text))) => text,
            Ok(_) => {
                tracing::warn!("a parser gave up on a document");
                Err("this file is broken and cannot be read".into())
            }
            Err(_) => {
                tracing::warn!("a parser hangs on a document");
                self.stuck().insert(mark);
                Err(TOO_LONG.into())
            }
        }
    }
}

pub(super) async fn read_apart(bytes: Vec<u8>) -> Result<String, String> {
    DESK.read(bytes, read).await
}

/// Collects text up to a limit in size and time, without trailing room and
/// empty stretches.
struct Sheet {
    text: String,
    blank: usize,
    until: Instant,
    is_cut: bool,
}

impl Sheet {
    fn new(until: Instant) -> Self {
        Self {
            text: String::new(),
            blank: 0,
            until,
            is_cut: false,
        }
    }

    /// Once this is so, it stays so.
    fn is_full(&mut self) -> bool {
        self.is_cut |= self.text.len() > MAX_TEXT_BYTES || Instant::now() > self.until;
        self.is_cut
    }

    fn line(&mut self, line: &str) {
        let line = line.trim_end();
        self.blank = if line.is_empty() { self.blank + 1 } else { 0 };
        if self.blank < 2 && !self.is_full() {
            self.text.push_str(line);
            self.text.push('\n');
        }
    }

    fn finish(mut self) -> String {
        if self.is_cut {
            self.text.push_str("[the rest is left out]\n");
        }
        self.text
    }
}

/// The last document that was read, because pages are asked for one by one.
#[derive(Default)]
pub(super) struct Kept(Mutex<Option<(Version, Arc<str>)>>);

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Version {
    pub path: std::path::PathBuf,
    pub bytes: u64,
    pub changed: Option<std::time::SystemTime>,
}

impl Kept {
    fn slot(&self) -> MutexGuard<'_, Option<(Version, Arc<str>)>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn get(&self, version: &Version) -> Option<Arc<str>> {
        let slot = self.slot();
        let (known, text) = slot.as_ref()?;
        (known == version).then(|| Arc::clone(text))
    }

    pub fn put(&self, version: Version, text: &Arc<str>) {
        *self.slot() = Some((version, Arc::clone(text)));
    }
}

#[cfg(test)]
pub(super) mod tests;
