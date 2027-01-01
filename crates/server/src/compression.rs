//! Host preference shared by the embedded owner and the designated Client.
//! Keep this out of config.toml so that the previous release can still read
//! the profile during a rollback. No conversation text belongs in this file.
use std::{
    fs,
    io::{ErrorKind, Write},
    path::Path,
};

use loki_core::Engine;
use serde::{Deserialize, Serialize};
use tempfile::NamedTempFile;

const FILE: &str = "context-compression.json";
const READ: &str = "無法讀取上下文壓縮設定。請檢查主機資料夾的檔案與權限。";
const SAVE: &str = "無法儲存上下文壓縮設定。";

#[derive(Clone, Copy, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Profile {
    enabled: bool,
    threshold: u32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Change {
    previous: Profile,
    next: Profile,
}

impl Profile {
    fn read(folder: &Path) -> Result<Self, &'static str> {
        let path = folder.join(FILE);
        match fs::symlink_metadata(&path) {
            Err(e) if e.kind() == ErrorKind::NotFound => {
                return Ok(Self {
                    enabled: true,
                    threshold: 80,
                });
            }
            Ok(meta) if meta.is_file() && meta.len() <= 1024 => {}
            _ => return Err(READ),
        }
        let value: Self =
            serde_json::from_slice(&fs::read(path).map_err(|_| READ)?).map_err(|_| READ)?;
        if !(50..=95).contains(&value.threshold) {
            return Err(READ);
        }
        Ok(value)
    }

    fn activate(self, engine: &Engine) {
        engine.set_compression_threshold(if self.enabled { self.threshold } else { 0 });
    }
}

pub(crate) fn initialize(folder: &Path, engine: &Engine) {
    match Profile::read(folder) {
        Ok(profile) => profile.activate(engine),
        Err(problem) => {
            tracing::warn!(%problem, "context compression disabled");
            engine.set_compression_threshold(0);
        }
    }
}

// Called under the host settings lock, after the socket permission check.
pub(crate) fn apply(
    folder: &Path,
    engine: &Engine,
    change: Option<Change>,
) -> Result<Profile, &'static str> {
    let current = Profile::read(folder)?;
    let Some(Change { previous, next }) = change else {
        current.activate(engine);
        return Ok(current);
    };
    if previous != current {
        return Err("上下文壓縮設定已變更，請重新讀取。");
    }
    if !(50..=95).contains(&next.threshold) {
        return Err("壓縮門檻須為 50 到 95 的整數。");
    }
    let mut file = NamedTempFile::new_in(folder).map_err(|_| SAVE)?;
    let bytes = serde_json::to_vec(&next).map_err(|_| SAVE)?;
    file.write_all(&bytes)
        .and_then(|()| file.as_file().sync_all())
        .map_err(|_| SAVE)?;
    file.persist(folder.join(FILE)).map_err(|_| SAVE)?;
    next.activate(engine);
    Ok(next)
}
