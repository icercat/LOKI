//! Files in the folders the user opened, and those that were handed over.

mod change;
mod documents;
mod folders;
mod identity;
mod look;
mod page;
mod read;
mod search;
mod text;

use std::{
    io,
    path::{Path, PathBuf},
    sync::Arc,
};

use loki_core::slots::{Tool, ToolError};
use serde::{Deserialize, Deserializer};

use self::folders::Places;
use super::{ToolsConfig, Workshop};

pub(crate) use folders::Folders;
pub(super) use look::seen;

/// Follows the id of a conversation whose files are about to be deleted. From
/// then on nobody reads them, even if one cannot be deleted yet.
pub const GONE: &str = ".gone";

fn failed(error: &io::Error) -> ToolError {
    ToolError(error.to_string())
}

async fn off_thread<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, ToolError> + Send + 'static,
) -> Result<T, ToolError> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|error| ToolError(error.to_string()))?
}

/// A path as models write it: with the `@` of an attachment, or in quotes.
fn written_path<'de, D: Deserializer<'de>>(given: D) -> Result<PathBuf, D::Error> {
    let written = String::deserialize(given)?;
    let path = written
        .trim()
        .trim_matches(|quote| matches!(quote, '"' | '\'' | '`'));
    let path = match Path::new(path).is_absolute() {
        true => path,
        false => path.trim_start_matches('@'),
    };
    Ok(path.into())
}

/// The tools for files. Each says itself whether it is of use right now.
pub(super) fn build(
    config: &ToolsConfig,
    workshop: &Workshop,
) -> Result<Vec<Arc<dyn Tool>>, String> {
    let folders = Folders::present(&config.folders);
    let places = Arc::new(Places::new(folders, workshop.data_dir, workshop.inbox)?);
    let mut tools: Vec<Arc<dyn Tool>> = vec![
        Arc::new(read::ListFolder(Arc::clone(&places))),
        Arc::new(read::ReadFile::new(Arc::clone(&places))),
        Arc::new(search::SearchFiles(Arc::clone(&places))),
    ];
    if let Some(eyes) = &workshop.eyes {
        tools.push(Arc::new(look::LookAtPicture {
            places: Arc::clone(&places),
            eyes: Arc::clone(eyes),
        }));
    }
    if config.write {
        let writer = Arc::new(change::Writer::new(places, workshop.data_dir));
        tools.push(Arc::new(change::WriteFile(Arc::clone(&writer))));
        tools.push(Arc::new(change::EditFile(writer)));
    }
    Ok(tools)
}
