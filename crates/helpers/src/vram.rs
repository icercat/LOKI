//! How full the graphics card is.

use std::sync::OnceLock;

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
