//! The text in PDF and Office files.

mod office;
mod pdf;

use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    path::Path,
    sync::Arc,
    time::Duration,
};

use tokio::sync::{Semaphore, oneshot};

use super::text::Text;

/// Past this, the thread is left alone; pages stop earlier by themselves.
const LIMIT: Duration = Duration::from_secs(45);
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

/// A document that hangs keeps this, so no second one can hang beside it.
static READING: Semaphore = Semaphore::const_new(1);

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
    if is_pdf(&bytes) {
        return pdf::read(bytes);
    }
    if bytes.starts_with(ZIP_MARK) {
        return office::read(&bytes);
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

/// Runs apart, because a parser may give up on a broken file in any way there
/// is.
pub(super) async fn read_apart(path: &Path, bytes: Vec<u8>) -> Result<String, String> {
    let place = tokio::time::timeout(LIMIT, READING.acquire());
    let Ok(Ok(place)) = place.await else {
        return Err("another document is still being read. Try again later".into());
    };
    let (done, result) = oneshot::channel();
    std::thread::Builder::new()
        .name("reading a document".into())
        .stack_size(STACK_BYTES)
        .spawn(move || {
            let _place = place;
            let _ = done.send(catch_unwind(AssertUnwindSafe(|| read(bytes))));
        })
        .map_err(|error| error.to_string())?;
    match tokio::time::timeout(LIMIT, result).await {
        Ok(Ok(Ok(text))) => text,
        Ok(_) => {
            tracing::warn!(path = %path.display(), "a parser gave up on a document");
            Err("this file is broken and cannot be read".into())
        }
        Err(_) => Err("this file takes too long to read".into()),
    }
}

/// Collects text up to a limit, without trailing room and empty stretches.
#[derive(Default)]
struct Sheet {
    text: String,
    blank: usize,
}

impl Sheet {
    fn is_full(&self) -> bool {
        self.text.len() > MAX_TEXT_BYTES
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
        if self.is_full() {
            self.text.push_str("[the rest is left out]\n");
        }
        self.text
    }
}

/// The last document that was read, because pages are asked for one by one.
#[derive(Default)]
pub(super) struct Kept(std::sync::Mutex<Option<(Version, Arc<str>)>>);

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Version {
    pub path: std::path::PathBuf,
    pub bytes: u64,
    pub changed: Option<std::time::SystemTime>,
}

impl Kept {
    fn slot(&self) -> std::sync::MutexGuard<'_, Option<(Version, Arc<str>)>> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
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
