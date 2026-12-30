//! Each side owns its own profile. An embedded host shares the desktop's GPU
//! reading, but its administrator can only change the server reserve.
use std::{
    fs,
    io::{ErrorKind, Write},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU32, Ordering},
    },
    time::{Duration, Instant},
};

use loki_helpers::MemorySample;
use serde::{Deserialize, Serialize};
use tempfile::NamedTempFile;

const MAX_MB: u32 = 1_048_576;
const READ: &str = "無法讀取 VRAM 預留設定，請檢查設定檔與權限。";
const SAVE: &str = "無法儲存 VRAM 預留設定，請檢查資料夾權限與磁碟空間。";

#[derive(Clone, Copy)]
pub enum Side {
    Desktop,
    Server,
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Command {
    Read {},
    Save { previous: u32, reserve_mb: u32 },
}

#[derive(Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Profile {
    reserve_mb: u32,
}

impl Profile {
    fn load(path: &Path) -> Result<Self, &'static str> {
        let bytes = match fs::read(path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Self::default()),
            Err(_) => return Err(READ),
        };
        let profile: Self = serde_json::from_slice(&bytes).map_err(|_| READ)?;
        if profile.reserve_mb > MAX_MB {
            return Err(READ);
        }
        Ok(profile)
    }
}

#[derive(Serialize)]
pub struct Snapshot {
    reserve_mb: u32,
    free_mb: Option<u32>,
    reason: Option<String>,
}

// The game buffer collects frames every 400 ms. Coalesce concurrent checks
// and cache missing counters too. There is no timer or polling worker.
struct Meter {
    last: tokio::sync::Mutex<Option<(Instant, Option<u32>)>>,
    measure: fn() -> Option<MemorySample>,
}

#[cfg(not(test))]
static GPU: Meter = Meter::new(loki_helpers::memory_sample);

// Unit tests exercise the real host and socket without consulting the machine.
#[cfg(test)]
static GPU: Meter = Meter::new(|| {
    Some(MemorySample {
        card: "Test".into(),
        total_mb: 8192,
        used_mb: 7500,
        free_mb: 475,
    })
});

impl Meter {
    const fn new(measure: fn() -> Option<MemorySample>) -> Self {
        Self {
            last: tokio::sync::Mutex::const_new(None),
            measure,
        }
    }

    async fn free_mb(&self) -> Option<u32> {
        let mut last = self.last.lock().await;
        if let Some((at, free)) = *last {
            let seconds = if free.is_some() { 5 } else { 30 };
            if at.elapsed() < Duration::from_secs(seconds) {
                return free;
            }
        }
        let free = tokio::time::timeout(
            Duration::from_secs(2),
            tokio::task::spawn_blocking(self.measure),
        )
        .await
        .ok()
        .and_then(Result::ok)
        .flatten()
        .filter(|sample| sample.total_mb > 0 && sample.free_mb <= sample.total_mb)
        .map(|sample| sample.free_mb);
        *last = Some((Instant::now(), free));
        free
    }
}

pub struct Budget {
    side: Side,
    path: PathBuf,
    // Never hold a frame, chat or dream on a disk flush.
    reserve_mb: AtomicU32,
    settings: Mutex<()>,
}

impl Budget {
    pub fn open(folder: &Path, side: Side) -> Arc<Self> {
        let path = folder.join(match side {
            Side::Desktop => "vram-desktop.json",
            Side::Server => "vram-server.json",
        });
        let profile = Profile::load(&path)
            .inspect_err(|problem| tracing::warn!(%problem, "VRAM reserve disabled"))
            .unwrap_or_default();
        Arc::new(Self {
            side,
            reserve_mb: AtomicU32::new(profile.reserve_mb),
            settings: Mutex::new(()),
            path,
        })
    }

    fn configure(&self, command: Command) -> Result<(), &'static str> {
        let _lock = self.settings.lock().map_err(|_| READ)?;
        let current = Profile::load(&self.path)?;
        self.reserve_mb.store(current.reserve_mb, Ordering::Relaxed);
        let Command::Save {
            previous,
            reserve_mb,
        } = command
        else {
            return Ok(());
        };
        if reserve_mb > MAX_MB {
            return Err("VRAM 預留量須為 0 到 1,048,576 MiB 的整數。");
        }
        if current.reserve_mb != previous {
            return Err("VRAM 預留設定已變更，請重新讀取。");
        }
        let profile = Profile { reserve_mb };
        let bytes = serde_json::to_vec(&profile).map_err(|_| SAVE)?;
        let mut temp = NamedTempFile::new_in(self.path.parent().ok_or(SAVE)?).map_err(|_| SAVE)?;
        temp.write_all(&bytes)
            .and_then(|()| temp.as_file().sync_all())
            .map_err(|_| SAVE)?;
        temp.persist(&self.path).map_err(|_| SAVE)?;
        self.reserve_mb.store(reserve_mb, Ordering::Relaxed);
        Ok(())
    }

    fn snapshot(&self, free_mb: Option<u32>) -> Snapshot {
        let reserve_mb = self.reserve_mb.load(Ordering::Relaxed);
        let reason = free_mb.filter(|&free| free < reserve_mb).map(|free| {
            let side = match self.side {
                Side::Desktop => "本機",
                Side::Server => "伺服器",
            };
            format!("{side}可用 VRAM 僅剩 {free} MiB，低於預留的 {reserve_mb} MiB。暫緩背景工作，稍後再試。")
        });
        Snapshot {
            reserve_mb,
            free_mb,
            reason,
        }
    }

    pub async fn apply(self: &Arc<Self>, command: Command) -> Result<Snapshot, String> {
        let budget = Arc::clone(self);
        tokio::task::spawn_blocking(move || budget.configure(command))
            .await
            .map_err(|_| SAVE)??;
        Ok(self.snapshot(GPU.free_mb().await))
    }

    /// Only a measured shortage defers work. Unknown is distinct from zero.
    pub async fn check(&self) -> Result<(), String> {
        if self.reserve_mb.load(Ordering::Relaxed) == 0 {
            return Ok(());
        }
        match self.snapshot(GPU.free_mb().await).reason {
            Some(reason) => Err(reason),
            None => Ok(()),
        }
    }
}

#[async_trait::async_trait]
impl loki_core::memory::BackgroundBudget for Budget {
    async fn ready(&self) -> bool {
        self.check().await.is_ok()
    }
}

#[cfg(test)]
mod tests;
