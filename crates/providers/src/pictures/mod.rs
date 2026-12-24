//! The pictures that a reply shows: from a web page the user let Loki read, or
//! from a folder that is open to it.

mod kept;
mod listing;
mod page;
mod shrink;

use std::{
    fs::File,
    io::Read,
    path::Path,
    sync::{Arc, Mutex, PoisonError},
};

use futures::StreamExt;
use loki_protocol::TraceStep;
use reqwest::{Client, Url, header::ACCEPT};
use thiserror::Error;
use tokio::sync::{Semaphore, SemaphorePermit};

use self::kept::{Kept, Key, Origin};
use crate::tools::{ToolsConfig, files::Folders, web};

pub use listing::is_missing_from;
pub(crate) use listing::with_list;
pub(crate) use page::{Sights, sights_of};

const SMALL: u32 = 720;
const LARGE: u32 = 2_000;
const ICON: u32 = 64;
const MAX_WEB_BYTES: usize = 12 * 1024 * 1024;
const MAX_FILE_BYTES: u64 = 40 * 1024 * 1024;
const MAX_FETCHING: usize = 6;
/// Each can take hundreds of megabytes for a moment.
const MAX_SHRINKING: usize = 2;
const MAX_WAITING: usize = 64;

/// Ready to be shown, whatever it was before.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picture {
    pub media_type: &'static str,
    pub data: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

/// Never says which address or path it is about.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum PictureError {
    #[error("no such picture is open to this conversation")]
    Unknown,
    #[error("the picture is too big")]
    TooBig,
    #[error("this is not a picture that can be shown")]
    NotAPicture,
    #[error("the site did not give the picture: {0}")]
    Refused(String),
    #[error("too many pictures were asked for at once")]
    Busy,
}

pub struct Pictures {
    web: Option<Client>,
    folders: Option<Arc<Folders>>,
    waiting: Semaphore,
    fetching: Semaphore,
    shrinking: Semaphore,
    kept: Mutex<Kept>,
}

/// Leave to ask for one picture. Taken before anything else is done for it.
pub struct Place<'a>(#[allow(dead_code)] SemaphorePermit<'a>);

/// Opens what the tools may read, and no more.
pub fn build_pictures(config: &ToolsConfig) -> Result<Pictures, String> {
    let web = (config.enabled && config.web)
        .then(web::public_client)
        .transpose()?;
    let folders = (config.enabled && !config.folders.is_empty())
        .then(|| Arc::new(Folders::present(&config.folders)));
    Ok(Pictures {
        web,
        folders,
        waiting: Semaphore::new(MAX_WAITING),
        fetching: Semaphore::new(MAX_FETCHING),
        shrinking: Semaphore::new(MAX_SHRINKING),
        kept: Mutex::default(),
    })
}

async fn off_thread<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, PictureError> + Send + 'static,
) -> Result<T, PictureError> {
    // A decoder that gives up on a broken file must not take anything with it.
    tokio::task::spawn_blocking(work)
        .await
        .unwrap_or(Err(PictureError::NotAPicture))
}

/// A JPEG of at most `longest` pixels a side, which every service can read.
pub(crate) fn for_a_model(picture: &[u8], longest: u32) -> Result<Vec<u8>, PictureError> {
    shrink::jpeg(picture, longest)
}

async fn download(client: &Client, address: Url) -> Result<Vec<u8>, PictureError> {
    let failed = |error: reqwest::Error| PictureError::Refused(error.without_url().to_string());
    let response = client
        .get(address)
        .header(
            ACCEPT,
            "image/webp,image/png,image/jpeg,image/gif;q=0.8,image/x-icon;q=0.8",
        )
        .send()
        .await
        .map_err(failed)?;
    let status = response.status();
    if !status.is_success() {
        return Err(PictureError::Refused(format!("HTTP {status}")));
    }
    let mut bytes = Vec::new();
    let mut stream = response.bytes_stream();
    while let Some(piece) = stream.next().await {
        bytes.extend_from_slice(&piece.map_err(failed)?);
        if bytes.len() > MAX_WEB_BYTES {
            return Err(PictureError::TooBig);
        }
    }
    Ok(bytes)
}

/// The file with its links resolved, and what tells this version of it apart.
fn locate(folders: &Folders, path: &Path) -> Result<Origin, PictureError> {
    let path = folders.resolve(path).map_err(|_| PictureError::Unknown)?;
    let about = path.metadata().map_err(|_| PictureError::Unknown)?;
    // A pipe or device could block forever.
    if !about.is_file() {
        return Err(PictureError::NotAPicture);
    }
    if about.len() > MAX_FILE_BYTES {
        return Err(PictureError::TooBig);
    }
    Ok(Origin::File {
        path,
        bytes: about.len(),
        changed: about.modified().ok(),
    })
}

fn read(path: &Path) -> Result<Vec<u8>, PictureError> {
    let mut bytes = Vec::new();
    File::open(path)
        .and_then(|file| file.take(MAX_FILE_BYTES).read_to_end(&mut bytes))
        .map_err(|_| PictureError::Unknown)?;
    Ok(bytes)
}

impl Pictures {
    fn kept(&self) -> std::sync::MutexGuard<'_, Kept> {
        self.kept.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn place(&self) -> Result<Place<'_>, PictureError> {
        let place = self.waiting.try_acquire();
        place.map(Place).map_err(|_| PictureError::Busy)
    }

    /// `steps` are those of the turn that read the page with the picture.
    pub async fn get(
        &self,
        _place: &Place<'_>,
        src: &str,
        large: bool,
        steps: &[TraceStep],
    ) -> Result<Arc<Picture>, PictureError> {
        let origin = self.find(src, steps).await?;
        let key = Key { origin, large };
        if let Some(picture) = self.kept().get(&key) {
            return Ok(picture);
        }
        let longest = match key.origin {
            Origin::Icon(_) => ICON,
            _ if large => LARGE,
            _ => SMALL,
        };
        let picture = Arc::new(self.make(&key.origin, longest).await?);
        self.kept().put(key, Arc::clone(&picture));
        Ok(picture)
    }

    async fn find(&self, src: &str, steps: &[TraceStep]) -> Result<Origin, PictureError> {
        if src.starts_with(listing::WEB) {
            return listing::address_of(steps, src)
                .map(Origin::Web)
                .ok_or(PictureError::Unknown);
        }
        if src.starts_with(listing::ICON) {
            return listing::icon_of(steps, src)
                .map(Origin::Icon)
                .ok_or(PictureError::Unknown);
        }
        let folders = Arc::clone(self.folders.as_ref().ok_or(PictureError::Unknown)?);
        let path = Path::new(src).to_owned();
        off_thread(move || locate(&folders, &path)).await
    }

    async fn make(&self, origin: &Origin, longest: u32) -> Result<Picture, PictureError> {
        // Only a host that is going away closes these.
        let closed = |_| PictureError::Busy;
        match origin {
            Origin::Web(address) | Origin::Icon(address) => {
                let client = self.web.as_ref().ok_or(PictureError::Unknown)?;
                web::check(address).map_err(PictureError::Refused)?;
                let _place = self.fetching.acquire().await.map_err(closed)?;
                let bytes = download(client, address.clone()).await?;
                let _turn = self.shrinking.acquire().await.map_err(closed)?;
                off_thread(move || shrink::shrink(&bytes, longest)).await
            }
            Origin::File { path, .. } => {
                let path = path.clone();
                let _turn = self.shrinking.acquire().await.map_err(closed)?;
                off_thread(move || shrink::shrink(&read(&path)?, longest)).await
            }
        }
    }
}

#[cfg(test)]
mod tests;
