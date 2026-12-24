//! How full the graphics card is.

use std::sync::LazyLock;

use nvml_wrapper::Nvml;
use serde::Serialize;

/// Of the card with the most memory, in megabytes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Vram {
    pub card: String,
    pub used_mb: u32,
    pub total_mb: u32,
}

/// `None` without an NVIDIA card: other makers have no common way to ask.
pub fn vram() -> Option<Vram> {
    // Finding the driver takes a moment, asking it does not.
    static DRIVER: LazyLock<Option<Nvml>> = LazyLock::new(|| Nvml::init().ok());
    let driver = DRIVER.as_ref()?;
    let megabytes = |bytes: u64| u32::try_from(bytes >> 20).unwrap_or(u32::MAX);
    (0..driver.device_count().ok()?)
        .filter_map(|index| {
            let card = driver.device_by_index(index).ok()?;
            let memory = card.memory_info().ok()?;
            Some(Vram {
                card: card.name().unwrap_or_default(),
                used_mb: megabytes(memory.used),
                total_mb: megabytes(memory.total),
            })
        })
        .max_by_key(|card| card.total_mb)
}
