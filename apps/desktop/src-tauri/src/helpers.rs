//! Fetching the voice and the hearing, asked for with one button.

use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex as Lock, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
};

use loki_helpers::{Helper, HelperError, Job, Store, default_folder, running};
use serde::Serialize;
use tauri::State;
use tokio::{sync::Mutex, task::JoinHandle};

use crate::shell::{Session, Shell};

const GIGABYTE: f64 = 1e9;

/// What the settings show about one helper.
#[derive(Debug, Default, Serialize)]
pub struct HelperView {
    /// Whether there is one for this computer.
    offered: bool,
    installed: bool,
    installing: bool,
    bytes: u64,
    bytes_here: u64,
    /// Zero when it does not use the graphics card.
    vram_mb: u64,
    /// Why the last download ended.
    problem: Option<String>,
}

struct Download {
    here: Arc<AtomicU64>,
    problem: Arc<Lock<Option<String>>>,
    task: JoinHandle<()>,
}

#[derive(Default)]
pub struct Downloads(Lock<HashMap<Job, Download>>);

#[cfg(windows)]
impl Downloads {
    pub fn update_idle(&self) -> bool {
        self.0
            .try_lock()
            .is_ok_and(|tasks| tasks.values().all(|d| d.task.is_finished()))
    }
}

fn known(job: Job) -> Option<(Helper, Store)> {
    Some((
        Helper::for_this_computer(job)?,
        Store::new(default_folder()?),
    ))
}

fn explain(error: &HelperError, missing: u64) -> String {
    match error {
        HelperError::Network(_) => "下載中斷，請檢查網路後再繼續".into(),
        HelperError::Damaged(_) => "下載的檔案不完整，請再試一次".into(),
        HelperError::DiskFull => {
            format!(
                "磁碟空間不足，至少還需要 {:.1} GB",
                missing as f64 / GIGABYTE
            )
        }
        HelperError::Busy => "另一個 Loki 正在安裝或移除，稍候再試".into(),
        HelperError::Unsupported => "這台電腦無法使用內建服務".into(),
        other => format!("無法安裝：{other}"),
    }
}

impl Downloads {
    fn view(&self, job: Job) -> HelperView {
        let Some((helper, store)) = known(job) else {
            return HelperView::default();
        };
        let downloads = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let download = downloads.get(&job);
        let installing = download.is_some_and(|download| !download.task.is_finished());
        let bytes_here = match download {
            Some(download) if installing => download.here.load(Ordering::Relaxed),
            _ => store.bytes_here(&helper),
        };
        let problem = download.filter(|_| !installing).and_then(|download| {
            let problem = download.problem.lock();
            problem.unwrap_or_else(PoisonError::into_inner).clone()
        });
        HelperView {
            offered: true,
            installed: store.is_installed(&helper),
            installing,
            bytes: helper.bytes(),
            bytes_here,
            vram_mb: helper.vram_mb,
            problem,
        }
    }

    fn begin(&self, job: Job) {
        let Some((helper, store)) = known(job) else {
            return;
        };
        let mut downloads = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if downloads.get(&job).is_some_and(|it| !it.task.is_finished()) {
            return;
        }
        let here = Arc::new(AtomicU64::new(store.bytes_here(&helper)));
        let problem = Arc::<Lock<Option<String>>>::default();
        let (count, end) = (Arc::clone(&here), Arc::clone(&problem));
        let task = tokio::spawn(async move {
            let progress = |bytes| count.store(bytes, Ordering::Relaxed);
            let installed = store.install(&helper, progress).await;
            if let Err(error) = installed {
                tracing::warn!(%error, ?job, "a helper was not installed");
                let missing = helper.bytes().saturating_sub(store.bytes_here(&helper));
                *end.lock().unwrap_or_else(PoisonError::into_inner) =
                    Some(explain(&error, missing));
            }
        });
        downloads.insert(
            job,
            Download {
                here,
                problem,
                task,
            },
        );
    }

    /// Ends a download and waits until it lets go of its files.
    async fn end(&self, job: Job) {
        let download = {
            let mut downloads = self.0.lock().unwrap_or_else(PoisonError::into_inner);
            downloads.remove(&job)
        };
        if let Some(download) = download {
            download.task.abort();
            // An error only says that it was ended.
            let _ = download.task.await;
        }
    }
}

#[tauri::command]
pub async fn helper_status(
    downloads: State<'_, Downloads>,
    job: Job,
) -> Result<HelperView, String> {
    Ok(downloads.view(job))
}

#[tauri::command]
pub async fn helper_install(
    downloads: State<'_, Downloads>,
    job: Job,
) -> Result<HelperView, String> {
    downloads.begin(job);
    Ok(downloads.view(job))
}

/// What has arrived stays for the next time.
#[tauri::command]
pub async fn helper_pause(downloads: State<'_, Downloads>, job: Job) -> Result<HelperView, String> {
    downloads.end(job).await;
    Ok(downloads.view(job))
}

#[tauri::command]
pub async fn helper_remove(
    shell: State<'_, Mutex<Shell>>,
    downloads: State<'_, Downloads>,
    job: Job,
) -> Result<Session, String> {
    downloads.end(job).await;
    let Some((helper, store)) = known(job) else {
        return Err(explain(&HelperError::Unsupported, 0));
    };
    // Held on to, or nobody could wait for its end.
    let running = running(job);
    let session = {
        let mut shell = shell.lock().await;
        if shell.stress_active() || running.as_ref().is_ok_and(|process| process.is_pinned()) {
            return Err("請先停止 VRAM 壓力測試，再移除模型".into());
        }
        shell.leave_helper(job).await?
    };
    if let Ok(running) = running {
        running.stop().await;
    }
    store.remove(&helper).await.map_err(|error| match error {
        HelperError::Busy => explain(&error, 0),
        error => format!("無法移除，關閉其他正在執行的 Loki 後再試：{error}"),
    })?;
    Ok(session)
}
