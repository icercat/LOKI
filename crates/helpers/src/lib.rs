//! Programs that Loki fetches and runs by itself, so nobody has to know what
//! llama.cpp is to hear Loki talk or to be remembered.

mod catalog;
mod run;
mod store;
pub mod update;
mod vram;

use serde::{Deserialize, Serialize};
use thiserror::Error;

pub use catalog::{Helper, Place, Source};
pub use run::{PinGuard, Running, running};
pub use store::{Store, default_folder};
#[cfg(windows)]
pub use vram::windows_memory;
pub use vram::{MemorySample, Vram, memory_sample, nvidia_memory, vram};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Job {
    /// Screen reading on the client.
    Vision,
    /// Reads aloud.
    Voice,
    /// Writes down what is said.
    Hearing,
    /// Finds memories by what they mean.
    Memory,
}

#[derive(Debug, Error)]
pub enum HelperError {
    #[error("there is no helper for this kind of computer")]
    Unsupported,
    #[error("not downloaded yet")]
    Missing,
    #[error("the download failed: {0}")]
    Network(String),
    #[error("a file arrived damaged: {0}")]
    Damaged(String),
    #[error("the disk is full")]
    DiskFull,
    #[error("it is being installed or removed somewhere else")]
    Busy,
    #[error("{0}")]
    Disk(String),
    #[error("it did not start: {0}")]
    Start(String),
}

impl From<std::io::Error> for HelperError {
    fn from(error: std::io::Error) -> Self {
        match error.kind() {
            std::io::ErrorKind::StorageFull => Self::DiskFull,
            _ => Self::Disk(error.to_string()),
        }
    }
}
