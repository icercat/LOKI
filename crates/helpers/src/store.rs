//! Fetches helpers and keeps them on disk.

use std::{
    fs::File,
    io::Read,
    path::{Path, PathBuf},
    time::Duration,
};

use futures::StreamExt;
use reqwest::{Client, StatusCode, header::RANGE};
use sha2::{Digest, Sha256};
use tokio::{fs, io::AsyncWriteExt};

use crate::{Helper, HelperError, Place, Source};

const FOLDER_ENV: &str = "LOKI_HELPERS_DIR";
const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
/// Without a single byte in this time, the connection is taken for dead.
const STALLED: Duration = Duration::from_secs(30);
/// Each picks up where the last one stopped.
const ATTEMPTS: u32 = 6;
const DOWNLOADS: &str = "downloads";

/// They are large and belong to this computer, so they do not live with the
/// conversations, which Windows may carry from one computer to another.
pub fn default_folder() -> Option<PathBuf> {
    std::env::var_os(FOLDER_ENV)
        .map(PathBuf::from)
        .or_else(|| dirs::data_local_dir().map(|folder| folder.join("Loki").join("helpers")))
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
        self.folder.join(format!("{}.done", &source.sha256[..16]))
    }

    fn part(&self, source: &Source) -> PathBuf {
        let name = format!("{}.part", &source.sha256[..16]);
        self.folder.join(DOWNLOADS).join(name)
    }

    fn has(&self, source: &Source) -> bool {
        let place = match &source.place {
            Place::Folder(name) | Place::File(name) => self.folder.join(name),
        };
        self.receipt(source).is_file() && place.exists()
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
        let client = Client::builder()
            .connect_timeout(CONNECT_TIMEOUT)
            .read_timeout(STALLED)
            .user_agent(concat!("loki/", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(|error| HelperError::Network(error.to_string()))?;
        let mut before = 0;
        for source in &helper.sources {
            if !self.has(source) {
                self.fetch(&client, source, &|here| progress(before + here))
                    .await?;
                self.put_in_place(source).await?;
            }
            before += source.bytes;
            progress(before);
        }
        Ok(())
    }

    async fn fetch(
        &self,
        client: &Client,
        source: &Source,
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
        let found = blocking(move || hash_of(&path)).await?;
        if found == source.sha256 {
            return Ok(());
        }
        // Kept, it would only be refused again.
        fs::remove_file(&part).await?;
        Err(HelperError::Damaged(source.url.clone()))
    }

    async fn put_in_place(&self, source: &Source) -> Result<(), HelperError> {
        let part = self.part(source);
        match &source.place {
            Place::File(name) => fs::rename(&part, self.folder.join(name)).await?,
            Place::Folder(name) => {
                let folder = self.folder.join(name);
                let (archive, is_zip) = (part.clone(), source.url.ends_with(".zip"));
                blocking(move || unpack(&archive, is_zip, &folder)).await?;
                fs::remove_file(&part).await?;
            }
        }
        fs::write(self.receipt(source), &source.url).await?;
        Ok(())
    }

    /// Takes away everything of this helper. It must not be running.
    pub async fn remove(&self, helper: &Helper) -> Result<(), HelperError> {
        let gone = |result: std::io::Result<()>| match result {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        };
        for source in &helper.sources {
            gone(fs::remove_file(self.receipt(source)).await)?;
            gone(fs::remove_file(self.part(source)).await)?;
            match &source.place {
                Place::File(name) => gone(fs::remove_file(self.folder.join(name)).await)?,
                Place::Folder(name) => gone(fs::remove_dir_all(self.folder.join(name)).await)?,
            }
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
    work: impl FnOnce() -> Result<T, HelperError> + Send + 'static,
) -> Result<T, HelperError> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|error| HelperError::Disk(error.to_string()))?
}

fn hash_of(path: &Path) -> Result<String, HelperError> {
    let mut file = File::open(path)?;
    let mut hash = Sha256::new();
    let mut piece = vec![0; 1 << 20];
    loop {
        let length = file.read(&mut piece)?;
        if length == 0 {
            break;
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
