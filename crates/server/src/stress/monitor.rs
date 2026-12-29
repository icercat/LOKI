//! Admission is sequential to avoid cold-start spikes. Once a model is
//! resident, its lease and the sampler continue while other jobs load.
use super::{Report, Row, Source, State, lock, plan::Target};
use loki_helpers::{HelperError, Job, MemorySample, memory_sample, running};
use loki_providers::residency::{Ollama, matches_name};
use std::time::Duration;
use tokio::{
    sync::oneshot,
    task::JoinSet,
    time::{Instant, sleep},
};

const POLL: Duration = Duration::from_secs(4);
const RENEW: Duration = Duration::from_secs(45);

async fn sample(report: &Report) -> Option<MemorySample> {
    let sample = tokio::task::spawn_blocking(memory_sample)
        .await
        .ok()
        .flatten();
    lock(report).sample(sample.clone());
    sample
}

pub(super) async fn run(report: Report, jobs: Vec<(usize, Target)>) {
    let mut workers = JoinSet::new();
    sample(&report).await;
    let sampling = report.clone();
    workers.spawn(async move {
        loop {
            sleep(Duration::from_secs(1)).await;
            sample(&sampling).await;
        }
    });
    for (index, target) in jobs {
        let (tx, rx) = oneshot::channel();
        let output = report.clone();
        lock(&report).models[index].status(State::Loading, "正在載入");
        workers.spawn(async move {
            let result = match target {
                Target::Helper(job) => helper(&output, index, job, tx).await,
                Target::Service {
                    client,
                    name,
                    embedding,
                    ..
                } => service(&output, index, client, name, embedding, tx).await,
            };
            if let Err(error) = result {
                lock(&output).models[index].status(State::Failed, error);
            }
        });
        // A failed worker drops its sender and does not cancel the other models.
        if rx.await.is_err() {
            let mut state = lock(&report);
            if state.models[index].state == State::Loading {
                state.models[index].status(State::Failed, "載入中斷");
            }
        }
    }
    while workers.join_next().await.is_some() {}
}

fn helper_error(error: HelperError) -> String {
    match error {
        HelperError::Missing => "尚未安裝，請先下載此模型",
        HelperError::Unsupported => "這個平台不支援此模型",
        HelperError::Busy => "模型正在安裝或移除",
        _ => "無法載入或維持模型，請確認記憶體、驅動程式與本機服務",
    }
    .into()
}

fn change(before: Option<&MemorySample>, after: Option<&MemorySample>) -> Option<u64> {
    let (a, b) = (before?, after?);
    if a.card != b.card || a.total_mb != b.total_mb {
        return None;
    }
    // GPU memory may also move for unrelated reasons. Never present this as
    // process accounting, or manufacture a zero from a drop in total usage.
    b.used_mb
        .checked_sub(a.used_mb)
        .filter(|&n| n > 0)
        .map(u64::from)
}

async fn helper(
    report: &Report,
    index: usize,
    job: Job,
    tx: oneshot::Sender<()>,
) -> Result<(), String> {
    let runner = tokio::task::spawn_blocking(move || running(job))
        .await
        .map_err(|_| "無法檢查內建模型")?
        .map_err(helper_error)?;
    let before = sample(report).await;
    let pin = runner.pin().await.map_err(helper_error)?;
    drop(runner);
    let after = sample(report).await;
    let cpu = job == Job::Memory || (cfg!(windows) && job == Job::Hearing);
    let delta = if !cpu && pin.started_for_test().await {
        change(before.as_ref(), after.as_ref()).map(|n| (n, Source::Delta))
    } else {
        None
    };
    let mut started = Some(tx);
    let mut usage = Usage::default();
    let first_pid = pin.process_id().await;
    loop {
        if started.is_none() {
            pin.ready().await.map_err(helper_error)?;
        }
        let measured = if cpu {
            None
        } else {
            let reading = usage.read(&pin).await;
            let original = pin.process_id().await == first_pid && first_pid.is_some();
            reading
                .map(|n| (n, Source::Process))
                .or(if original { delta } else { None })
        };
        {
            let mut output = lock(report);
            let row = &mut output.models[index];
            row.status(
                State::Ready,
                if cpu {
                    "已載入 CPU，未配置 GPU 推論"
                } else {
                    "內建服務已載入"
                },
            );
            row.measured(measured);
        }
        if let Some(tx) = started.take() {
            let _ = tx.send(());
        }
        sleep(POLL).await;
    }
}

// WDDM doesn't attribute per-process usage through NVML. Avoid repeatedly
// starting a counter reader while the helper and its allocation are stable.
#[derive(Default)]
struct Usage {
    #[cfg(windows)]
    last: Option<(u32, Instant, Option<u64>, bool)>,
}

impl Usage {
    async fn read(&mut self, pin: &loki_helpers::PinGuard) -> Option<u64> {
        if let Some(value) = pin.process_vram_mb().await {
            return Some(u64::from(value));
        }
        #[cfg(windows)]
        {
            let pid = pin.process_id().await?;
            if let Some((known, time, value, retry)) = self.last
                && known == pid
                && time.elapsed() < if retry { POLL } else { Duration::from_secs(30) }
            {
                return value;
            }
            let result = dedicated_mb(pid).await;
            if pin.process_id().await != Some(pid) {
                return None;
            }
            // The first WDDM counter may arrive after the helper's health
            // endpoint. Retry once promptly, then back off even if unsupported.
            let retry = result.is_none() && self.last.is_none_or(|(known, ..)| known != pid);
            self.last = Some((pid, Instant::now(), result, retry));
            result
        }
        #[cfg(not(windows))]
        None
    }
}

#[cfg(windows)]
async fn dedicated_mb(pid: u32) -> Option<u64> {
    // The filter contains only the numeric PID of our own helper. Do not
    // report shared system RAM, another program's allocation or a sum of GPUs.
    let program = std::path::PathBuf::from(std::env::var_os("SystemRoot")?)
        .join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
    let query = format!(
        r#"$ErrorActionPreference='Stop'; Get-CimInstance -ClassName Win32_PerfFormattedData_GPUPerformanceCounters_GPUProcessMemory -Filter "Name LIKE 'pid[_]{pid}[_]%'" | ForEach-Object {{ if ($_.DedicatedUsage -gt 0) {{ [Console]::WriteLine([uint64]$_.DedicatedUsage) }} }}"#
    );
    let mut command = tokio::process::Command::new(program);
    command
        .creation_flags(0x0800_0000)
        .kill_on_drop(true)
        .args([
            "-NoLogo",
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            &query,
        ]);
    let output = tokio::time::timeout(Duration::from_secs(5), command.output())
        .await
        .ok()?
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let bytes = std::str::from_utf8(&output.stdout)
        .ok()?
        .trim()
        .parse::<u64>()
        .ok()?;
    (bytes > 0).then_some(bytes.div_ceil(1 << 20))
}

fn residency(row: &mut Row, name: &str, list: &[(String, u64)]) -> bool {
    let Some((_, bytes)) = list.iter().find(|(model, _)| matches_name(name, model)) else {
        row.status(
            State::Evicted,
            "目前未常駐，可能被 Ollama 換出。請確認顯存和同時載入上限。",
        );
        return false;
    };
    row.status(
        State::Ready,
        if *bytes == 0 {
            "已載入，Ollama 回報 GPU 用量為零"
        } else {
            "已由 Ollama 確認常駐"
        },
    );
    row.measured(Some((bytes.div_ceil(1 << 20), Source::Ollama)));
    true
}

async fn service(
    report: &Report,
    index: usize,
    client: Ollama,
    name: String,
    embedding: bool,
    tx: oneshot::Sender<()>,
) -> Result<(), String> {
    client.hold(&name, embedding).await?;
    let mut renewed = Instant::now();
    let mut first = Some(tx);
    loop {
        let resident = match client.loaded().await {
            Ok(list) => residency(&mut lock(report).models[index], &name, &list),
            Err(error) => {
                lock(report).models[index].status(State::Failed, error);
                false
            }
        };
        if let Some(tx) = first.take() {
            sample(report).await;
            let _ = tx.send(());
        }
        // Never fight another model for the last slot. If Ollama evicts
        // this model, show it and only renew once it actually returns.
        if resident && renewed.elapsed() >= RENEW {
            client.hold(&name, embedding).await?;
            renewed = Instant::now();
        }
        sleep(POLL).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn never_use_missing_or_negative_card_deltas_as_model_usage() {
        let make = |mb| MemorySample {
            card: "test".into(),
            total_mb: 1024,
            used_mb: mb,
            free_mb: 1024 - mb,
        };
        assert_eq!(change(None, Some(&make(50))), None);
        assert_eq!(change(Some(&make(30)), Some(&make(20))), None);
        assert_eq!(change(Some(&make(31)), Some(&make(105))), Some(74));
        assert_eq!(
            change(
                Some(&make(10)),
                Some(&MemorySample {
                    card: "other".into(),
                    ..make(25)
                })
            ),
            None
        );
    }

    #[test]
    fn eviction_clears_an_old_reading_and_allows_a_real_zero() {
        let mut row = Row {
            role: "聊天".into(),
            name: "model".into(),
            state: State::Loading,
            detail: String::new(),
            vram_mb: None,
            source: None,
        };
        assert!(residency(
            &mut row,
            "model",
            &[("model:latest".into(), 4 * 1024 * 1024)]
        ));
        assert_eq!(row.vram_mb, Some(4));
        assert_eq!(row.source, Some(Source::Ollama));
        assert!(!residency(&mut row, "model", &[("other".into(), 12)]));
        assert_eq!(row.state, State::Evicted);
        assert_eq!(row.vram_mb, None);
        assert_eq!(row.source, None);
        assert!(residency(&mut row, "model", &[("model".into(), 0)]));
        assert_eq!(row.vram_mb, Some(0));
    }
}
