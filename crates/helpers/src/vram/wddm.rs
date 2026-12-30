//! Windows exposes dedicated usage by adapter LUID. Match the full ID against
//! DirectX, never the enumeration order or the 32-bit Win32_VideoController RAM.
use super::{MemorySample, megabytes};
use serde::Deserialize;
use std::collections::BTreeMap;
use winreg::{RegKey, enums::HKEY_LOCAL_MACHINE};

struct Adapter {
    id: u64,
    name: String,
    capacity: u64,
}

fn adapter(key: RegKey) -> Option<Adapter> {
    let capacity = key.get_value("DedicatedVideoMemory").ok()?;
    let id = key.get_value("AdapterLuid").ok()?;
    let name: String = key.get_value("Description").ok()?;
    if id == 0 || megabytes(capacity) == 0 || name.trim().is_empty() {
        return None;
    }
    Some(Adapter { id, name, capacity })
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Counter {
    name: String,
    dedicated_usage: Option<u64>,
}

fn luid(instance: &str) -> Option<u64> {
    let (parts, physical) = instance.strip_prefix("luid_0x")?.split_once("_phys_")?;
    physical.parse::<u32>().ok()?;
    let (high, low) = parts.split_once("_0x")?;
    let half = |s| u32::from_str_radix(s, 16).ok().map(u64::from);
    Some((half(high)? << 32) | half(low)?)
}

fn matched(adapters: impl Iterator<Item = Adapter>, counters: Vec<Counter>) -> Vec<MemorySample> {
    let mut by_id = BTreeMap::new();
    for row in counters {
        if let Some(id) = luid(&row.name) {
            // Linked physical adapters share an ID. Their usage cannot be
            // assigned to a specific physical card from this counter alone.
            by_id
                .entry(id)
                .and_modify(|used| *used = None)
                .or_insert(row.dedicated_usage);
        }
    }
    let mut cards: Vec<_> = adapters
        .filter_map(|gpu| {
            let used = by_id.remove(&gpu.id)??;
            Some(MemorySample {
                card: gpu.name,
                total_mb: megabytes(gpu.capacity),
                used_mb: megabytes(used),
                free_mb: megabytes(gpu.capacity.saturating_sub(used)),
            })
        })
        .collect();
    cards.sort_by_key(|card| std::cmp::Reverse(card.total_mb));
    cards
}

pub fn samples() -> Result<Vec<MemorySample>, &'static str> {
    let root = RegKey::predef(HKEY_LOCAL_MACHINE)
        .open_subkey(r"SOFTWARE\Microsoft\DirectX")
        .map_err(|_| "directx_unavailable")?;
    let adapters = root
        .enum_keys()
        .flatten()
        .filter_map(|key| adapter(root.open_subkey(key).ok()?));
    let counters = wmi::WMIConnection::new()
        .map_err(|_| "wmi_unavailable")?
        .raw_query("SELECT Name, DedicatedUsage FROM Win32_PerfFormattedData_GPUPerformanceCounters_GPUAdapterMemory")
        .map_err(|_| "gpu_counters_unavailable")?;
    let cards = matched(adapters, counters);
    if cards.is_empty() {
        return Err("no_matching_adapter");
    }
    Ok(cards)
}

#[cfg(test)]
mod tests {
    use super::*;
    const MIB: u64 = 1 << 20;

    fn gpu(id: u64, name: &str, mb: u64) -> Adapter {
        Adapter {
            id,
            name: name.into(),
            capacity: mb * MIB,
        }
    }

    fn row(id: &str, mb: u64) -> Counter {
        Counter {
            name: format!("luid_0x{id}"),
            dedicated_usage: Some(mb * MIB),
        }
    }

    #[test]
    fn matches_both_luid_halves_and_ignores_stale_devices_and_shared_memory() {
        let adapters = [
            gpu(1, "iGPU", 512),
            gpu(2, "Disconnected", 32768),
            gpu(0xab_0000_0001, "AMD Radeon", 16384),
        ];
        let counters = vec![
            row("000000AB_0x00000001_phys_0", 5123),
            row("00000000_0x00000001_phys_0", 0),
        ];
        let cards = matched(adapters.into_iter(), counters);
        assert_eq!(cards.len(), 2);
        assert_eq!(cards[0].card, "AMD Radeon");
        assert_eq!(
            (cards[0].total_mb, cards[0].used_mb, cards[0].free_mb),
            (16384, 5123, 11261)
        );
        assert_eq!(cards[1].used_mb, 0);
    }

    #[test]
    fn refuses_to_guess_missing_or_linked_physical_usage() {
        let mut missing = row("0_0x2_phys_0", 0);
        missing.dedicated_usage = None;
        let counters = vec![
            row("0_0x1_phys_0", 3),
            row("0_0x1_phys_1", 5),
            missing,
            row("oops", 10),
        ];
        let adapters = (1..=3).map(|id| gpu(id, "GPU", 2048));
        assert!(matched(adapters, counters).is_empty());
    }

    #[test]
    #[ignore = "requires live Windows GPU counters"]
    fn live_adapters() {
        let cards = samples().unwrap();
        println!("{cards:?}");
        println!("Selected: {:?}", crate::memory_sample());
        assert!(
            cards
                .iter()
                .all(|card| card.total_mb > 0 && card.free_mb <= card.total_mb)
        );
    }
}
