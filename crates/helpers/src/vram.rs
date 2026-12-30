//! How full the graphics card is.

use std::sync::OnceLock;

use nvml_wrapper::{
    Device, Nvml,
    enums::device::UsedGpuMemory,
    struct_wrappers::device::{MemoryInfo, ProcessInfo},
};
use serde::Serialize;

#[cfg(windows)]
mod wddm;

/// Of the card with the most memory, in megabytes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Vram {
    pub card: String,
    pub used_mb: u32,
    pub total_mb: u32,
}

/// One reading in MiB. NVML can account for driver reservations separately.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MemorySample {
    pub card: String,
    pub total_mb: u32,
    pub used_mb: u32,
    pub free_mb: u32,
}

fn megabytes(bytes: u64) -> u32 {
    u32::try_from(bytes >> 20).unwrap_or(u32::MAX)
}

impl MemorySample {
    fn new(card: String, memory: MemoryInfo) -> Self {
        Self {
            card,
            total_mb: megabytes(memory.total),
            used_mb: megabytes(memory.used),
            free_mb: megabytes(memory.free),
        }
    }
}

/// Use the same selection and tie-breaking rule for both device and process readings.
fn largest_card() -> Option<(Device<'static>, MemoryInfo)> {
    // Finding the driver takes a moment, asking it does not. One that is not
    // there yet, soon after the start of the computer, is looked for again.
    static DRIVER: OnceLock<Nvml> = OnceLock::new();
    let driver = match DRIVER.get() {
        Some(driver) => driver,
        None => {
            let found = Nvml::init().ok()?;
            DRIVER.get_or_init(|| found)
        }
    };
    (0..driver.device_count().ok()?)
        .filter_map(|index| {
            let card = driver.device_by_index(index).ok()?;
            let memory = card.memory_info().ok()?;
            Some((card, memory))
        })
        .max_by_key(|(_, memory)| megabytes(memory.total))
}

/// CUDA selection and admission must not mistake Vulkan/UMA memory for CUDA.
pub fn nvidia_memory() -> Option<MemorySample> {
    let (card, memory) = largest_card()?;
    Some(MemorySample::new(card.name().unwrap_or_default(), memory))
}

/// All Windows dedicated-memory counters, largest first. Error codes are safe
/// to include in a diagnostic report. Never pass a raw WMI error to the UI.
#[cfg(windows)]
pub use wddm::samples as windows_memory;

/// Prefer the existing CUDA device. On other Windows systems use the largest
/// live adapter with dedicated memory. Async callers use a blocking worker.
pub fn memory_sample() -> Option<MemorySample> {
    let sample = nvidia_memory();
    #[cfg(windows)]
    let sample = sample.or_else(|| windows_memory().ok()?.into_iter().next());
    sample
}

pub fn vram() -> Option<Vram> {
    let sample = memory_sample()?;
    Some(Vram {
        card: sample.card,
        used_mb: sample.used_mb,
        total_mb: sample.total_mb,
    })
}

pub(crate) fn process_vram_mb(pid: u32) -> Option<u32> {
    let (card, _) = largest_card()?;
    #[cfg(windows)]
    if card.driver_model().ok()?.current != nvml_wrapper::enum_wrappers::device::DriverModel::WDM {
        return None;
    }
    attributed_mb(pid, card.running_compute_processes().ok()?)
}

fn attributed_mb(pid: u32, processes: Vec<ProcessInfo>) -> Option<u32> {
    // Combine a process's instances on this device before rounding. An
    // unavailable row makes even a partial total misleading.
    let bytes = processes
        .into_iter()
        .filter(|process| process.pid == pid)
        .try_fold(0_u64, |total, process| match process.used_gpu_memory {
            UsedGpuMemory::Used(bytes) => total.checked_add(bytes),
            UsedGpuMemory::Unavailable => None,
        })?;
    u32::try_from(bytes >> 20).ok().filter(|&mb| mb != 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIB: u64 = 1 << 20;

    #[test]
    fn free_comes_from_the_same_driver_reading() {
        let sample = MemorySample::new(
            "GPU".into(),
            MemoryInfo {
                total: 1024 * MIB,
                used: 512 * MIB + 1,
                free: 480 * MIB - 1,
                reserved: 32 * MIB,
                version: 0,
            },
        );
        assert_eq!(sample.total_mb, 1024);
        assert_eq!(sample.used_mb, 512);
        assert_eq!(sample.free_mb, 479);
        assert_eq!(megabytes(u64::MAX), u32::MAX);
    }

    fn row(pid: u32, used_gpu_memory: UsedGpuMemory) -> ProcessInfo {
        ProcessInfo {
            pid,
            used_gpu_memory,
            gpu_instance_id: None,
            compute_instance_id: None,
        }
    }

    #[test]
    fn process_readings_require_positive_attributed_memory() {
        use UsedGpuMemory::{Unavailable, Used};
        let other = row(2, Used(500 * MIB));
        assert_eq!(attributed_mb(1, vec![other.clone()]), None);
        assert_eq!(attributed_mb(1, vec![row(1, Unavailable)]), None);
        assert_eq!(attributed_mb(1, vec![row(1, Used(0))]), None);
        assert_eq!(
            attributed_mb(1, vec![row(1, Used(MIB)), row(1, Unavailable)]),
            None
        );
        assert_eq!(
            attributed_mb(
                1,
                vec![other, row(1, Used(3 * MIB / 2)), row(1, Used(MIB / 2))]
            ),
            Some(2)
        );
    }
}
