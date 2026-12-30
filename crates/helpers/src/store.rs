//! Fetches helpers and keeps them on disk.

use std::{
    fs::{File, TryLockError},
    io::Read,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use futures::StreamExt;
use reqwest::{Client, StatusCode, header::RANGE};
use sha2::{Digest, Sha256};
use tokio::{fs, io::AsyncWriteExt};

use crate::{Helper, HelperError, Job, Place, Source};

const FOLDER_ENV: &str = "LOKI_OMNI_HELPERS_DIR";
const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
/// Without a single byte in this time, the connection is taken for dead.
const STALLED: Duration = Duration::from_secs(30);
/// Each picks up where the last one stopped.
const ATTEMPTS: u32 = 6;
const DOWNLOADS: &str = "downloads";
/// What is on its way out. Moving something here takes it away at once.
const LEAVING: &str = "leaving";
/// Unpacking that was given up ends by itself in this time, and so does the
/// hold of a program on its files.
const PATIENCE: Duration = Duration::from_secs(20);
const ASK_AGAIN: Duration = Duration::from_millis(200);

/// Work on one helper, by one program at a time. It lasts as long as any part
/// of the work does, also a part that cannot be interrupted.
type Turn = Arc<File>;

/// Tells work on another thread that nobody waits for it any more.
#[derive(Default)]
struct GivenUp(Arc<AtomicBool>);

impl Drop for GivenUp {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

/// They are large and belong to this computer, so they do not live with the
/// conversations, which Windows may carry from one computer to another.
pub fn default_folder() -> Option<PathBuf> {
    std::env::var_os(FOLDER_ENV)
        .map(PathBuf::from)
        .or_else(|| dirs::data_local_dir().map(|folder| folder.join("Loki Omni").join("helpers")))
}

#[derive(Debug, Clone)]
pub struct Store {
    folder: PathBuf,
}

impl Store {
    pub fn new(folder: PathBuf) -> Self {
        Self { folder }
    }

    pub fn folder(&self) -> &Path {
        &self.folder
    }

    /// Written once a source is complete and in its place.
    fn receipt(&self, source: &Source) -> PathBuf {
        self.folder.join(format!("{}.done", name_of(source)))
    }

    /// As it was named before two helpers could share an archive.
    fn old_receipt(&self, source: &Source) -> PathBuf {
        self.folder.join(format!("{}.done", &source.sha256[..16]))
    }

    fn part(&self, source: &Source) -> PathBuf {
        let name = format!("{}.part", name_of(source));
        self.folder.join(DOWNLOADS).join(name)
    }

    fn has(&self, source: &Source) -> bool {
        let place = match &source.place {
            Place::Folder(name) | Place::File(name) => self.folder.join(name),
        };
        (self.receipt(source).is_file() || self.old_receipt(source).is_file()) && place.exists()
    }

    pub fn is_installed(&self, helper: &Helper) -> bool {
        helper.sources.iter().all(|source| self.has(source))
    }

    /// What is on disk already, a stopped download included.
    pub fn bytes_here(&self, helper: &Helper) -> u64 {
        let here = |source: &Source| match self.has(source) {
            true => source.bytes,
            false => std::fs::metadata(self.part(source)).map_or(0, |part| part.len()),
        };
        helper.sources.iter().map(here).sum()
    }

    /// Fetches what is missing. `progress` gets the bytes that are here, of all
    /// of them. Dropping the future stops it; the next call goes on from there.
    pub async fn install(
        &self,
        helper: &Helper,
        progress: impl Fn(u64) + Send + Sync,
    ) -> Result<(), HelperError> {
        fs::create_dir_all(self.folder.join(DOWNLOADS)).await?;
        let turn = self.turn(helper.job).await?;
        let client = Client::builder()
            .connect_timeout(CONNECT_TIMEOUT)
            .read_timeout(STALLED)
            .user_agent(concat!("loki/", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(|error| HelperError::Network(error.to_string()))?;
        let mut before = 0;
        for source in &helper.sources {
            if !self.has(source) {
                self.fetch(&client, source, &turn, &|here| progress(before + here))
                    .await?;
                self.put_in_place(source, &turn).await?;
            }
            before += source.bytes;
            progress(before);
        }
        Ok(())
    }

    async fn turn(&self, job: Job) -> Result<Turn, HelperError> {
        let name = match job {
            Job::Vision => "vision.lock",
            Job::Voice => "voice.lock",
            Job::Hearing => "hearing.lock",
            Job::Memory => "memory.lock",
        };
        let file = File::create(self.folder.join(name))?;
        let begun = Instant::now();
        loop {
            match file.try_lock() {
                Ok(()) => return Ok(Arc::new(file)),
                Err(TryLockError::WouldBlock) if begun.elapsed() < PATIENCE => {
                    tokio::time::sleep(ASK_AGAIN).await;
                }
                Err(TryLockError::WouldBlock) => return Err(HelperError::Busy),
                Err(TryLockError::Error(error)) => return Err(error.into()),
            }
        }
    }

    async fn fetch(
        &self,
        client: &Client,
        source: &Source,
        turn: &Turn,
        progress: &(impl Fn(u64) + Send + Sync),
    ) -> Result<(), HelperError> {
        let part = self.part(source);
        let mut attempt = 0;
        loop {
            attempt += 1;
            match receive(client, source, &part, progress).await {
                Ok(()) => break,
                Err(HelperError::Network(problem)) if attempt < ATTEMPTS => {
                    tracing::warn!(%problem, attempt, "a download was interrupted");
                    tokio::time::sleep(Duration::from_secs(1 << attempt)).await;
                }
                Err(error) => return Err(error),
            }
        }
        let path = part.clone();
        let given_up = GivenUp::default();
        let is_given_up = Arc::clone(&given_up.0);
        let found = blocking(turn, move || hash_of(&path, &is_given_up)).await?;
        if found == source.sha256 {
            return Ok(());
        }
        // Kept, it would only be refused again.
        fs::remove_file(&part).await?;
        Err(HelperError::Damaged(source.url.clone()))
    }

    async fn put_in_place(&self, source: &Source, turn: &Turn) -> Result<(), HelperError> {
        let part = self.part(source);
        match &source.place {
            Place::File(name) => fs::rename(&part, self.folder.join(name)).await?,
            Place::Folder(name) => {
                let folder = self.folder.join(name);
                let (archive, is_zip) = (part.clone(), source.url.ends_with(".zip"));
                blocking(turn, move || unpack(&archive, is_zip, &folder)).await?;
                fs::remove_file(&part).await?;
            }
        }
        fs::write(self.receipt(source), &source.url).await?;
        Ok(())
    }

    /// Takes away everything of this helper. It must not be running.
    pub async fn remove(&self, helper: &Helper) -> Result<(), HelperError> {
        let leaving = self.folder.join(LEAVING);
        fs::create_dir_all(&leaving).await?;
        let _turn = self.turn(helper.job).await?;
        for source in &helper.sources {
            let (Place::File(name) | Place::Folder(name)) = &source.place;
            // Whole or not at all, so that it never looks installed with
            // half of its files.
            move_away(&self.folder.join(name), &leaving.join(name)).await?;
            gone(fs::remove_file(self.receipt(source)).await)?;
            gone(fs::remove_file(self.old_receipt(source)).await)?;
            gone(fs::remove_file(self.part(source)).await)?;
            let old = leaving.join(name);
            gone(match &source.place {
                Place::File(_) => fs::remove_file(old).await,
                Place::Folder(_) => fs::remove_dir_all(old).await,
            })?;
        }
        Ok(())
    }

    /// The program itself. Some archives have a folder of their own inside.
    pub fn program(&self, helper: &Helper) -> Option<PathBuf> {
        let name = format!("{}{}", helper.program, std::env::consts::EXE_SUFFIX);
        let folder = self.folder.join(helper.folder);
        let inside = std::fs::read_dir(&folder).ok()?.flatten();
        std::iter::once(folder)
            .chain(
                inside
                    .map(|entry| entry.path())
                    .filter(|path| path.is_dir()),
            )
            .map(|folder| folder.join(&name))
            .find(|path| path.is_file())
    }
}

/// Two helpers may use the same archive, each in a place of its own.
fn name_of(source: &Source) -> String {
    let (Place::Folder(place) | Place::File(place)) = &source.place;
    format!("{}-{place}", &source.sha256[..16])
}

fn gone(result: std::io::Result<()>) -> std::io::Result<()> {
    match result {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

/// Windows does not let go of a program's files the moment it ends.
async fn move_away(from: &Path, to: &Path) -> Result<(), HelperError> {
    let begun = Instant::now();
    loop {
        // Left behind by an earlier try.
        gone(match fs::metadata(to).await {
            Ok(old) if old.is_dir() => fs::remove_dir_all(to).await,
            _ => fs::remove_file(to).await,
        })?;
        match gone(fs::rename(from, to).await) {
            Err(_) if begun.elapsed() < PATIENCE => tokio::time::sleep(ASK_AGAIN).await,
            other => return Ok(other?),
        }
    }
}

/// Adds to what an earlier attempt has left.
async fn receive(
    client: &Client,
    source: &Source,
    part: &Path,
    progress: &(impl Fn(u64) + Send + Sync),
) -> Result<(), HelperError> {
    let network = |error: reqwest::Error| HelperError::Network(error.without_url().to_string());
    let mut here = fs::metadata(part).await.map_or(0, |part| part.len());
    if here > source.bytes {
        here = 0;
    }
    if here == source.bytes {
        return Ok(());
    }
    let mut request = client.get(&source.url);
    if here > 0 {
        request = request.header(RANGE, format!("bytes={here}-"));
    }
    let response = request
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(network)?;
    let goes_on = here > 0 && response.status() == StatusCode::PARTIAL_CONTENT;
    if !goes_on {
        here = 0;
    }
    let mut file = fs::OpenOptions::new()
        .create(true)
        .write(true)
        .append(goes_on)
        .truncate(!goes_on)
        .open(part)
        .await?;
    let mut stream = response.bytes_stream();
    while let Some(piece) = stream.next().await {
        let piece = piece.map_err(network)?;
        file.write_all(&piece).await?;
        here += piece.len() as u64;
        if here > source.bytes {
            return Err(HelperError::Damaged(source.url.clone()));
        }
        progress(here);
    }
    file.flush().await?;
    if here < source.bytes {
        return Err(HelperError::Network("it ended too early".into()));
    }
    Ok(())
}

async fn blocking<T: Send + 'static>(
    turn: &Turn,
    work: impl FnOnce() -> Result<T, HelperError> + Send + 'static,
) -> Result<T, HelperError> {
    let turn = Arc::clone(turn);
    let work = move || {
        let _turn = turn;
        work()
    };
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|error| HelperError::Disk(error.to_string()))?
}

fn hash_of(path: &Path, is_given_up: &AtomicBool) -> Result<String, HelperError> {
    let mut file = File::open(path)?;
    let mut hash = Sha256::new();
    let mut piece = vec![0; 1 << 20];
    loop {
        let length = file.read(&mut piece)?;
        if length == 0 {
            break;
        }
        if is_given_up.load(Ordering::Relaxed) {
            return Err(HelperError::Busy);
        }
        hash.update(&piece[..length]);
    }
    let bytes = hash.finalize();
    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

/// Both kinds refuse to write outside of the folder.
fn unpack(archive: &Path, is_zip: bool, folder: &Path) -> Result<(), HelperError> {
    std::fs::create_dir_all(folder)?;
    let file = File::open(archive)?;
    if is_zip {
        return zip::ZipArchive::new(file)
            .and_then(|mut archive| archive.extract(folder))
            .map_err(|error| match error {
                zip::result::ZipError::Io(error) => error.into(),
                other => HelperError::Disk(other.to_string()),
            });
    }
    tar::Archive::new(flate2::read::GzDecoder::new(file)).unpack(folder)?;
    Ok(())
}
