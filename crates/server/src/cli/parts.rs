//! The voice, the hearing and the memory that Loki fetches and runs itself.

use std::{
    fmt,
    path::Path,
    sync::atomic::{AtomicU64, Ordering},
};

use clap::ValueEnum;
use loki_helpers::{Helper, Job, Store, default_folder};
use loki_server::{HostConfig, SettingError, change_table};
use toml::Table;

use crate::{
    Outcome,
    forms::{Service, changed, text},
    remote,
};

pub const BUILT_IN: &str = "built_in";

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum Part {
    Voice,
    Hearing,
    Memory,
}

/// As in the config file and on the command line.
impl fmt::Display for Part {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str(match self {
            Self::Voice => "voice",
            Self::Hearing => "hearing",
            Self::Memory => "memory",
        })
    }
}

impl Part {
    fn job(self) -> Job {
        match self {
            Self::Voice => Job::Voice,
            Self::Hearing => Job::Hearing,
            Self::Memory => Job::Memory,
        }
    }

    /// What does without it. Memory still compares words.
    fn without(self) -> &'static str {
        match self {
            Self::Voice | Self::Hearing => "off",
            Self::Memory => "lexical",
        }
    }

    /// Fields that stay whichever service does the work.
    pub fn own_fields(self) -> &'static [&'static str] {
        match self {
            Self::Memory => &["recall"],
            Self::Voice | Self::Hearing => &[],
        }
    }

    pub fn table(self, config: &HostConfig) -> &Table {
        match self {
            Self::Voice => &config.voice,
            Self::Hearing => &config.hearing,
            Self::Memory => &config.memory,
        }
    }

    pub fn is_built_in(self, config: &HostConfig) -> bool {
        text(self.table(config), "kind") == BUILT_IN
    }
}

fn helper(what: Part) -> Result<(Helper, Store), &'static str> {
    let helper = Helper::for_this_computer(what.job())
        .ok_or("there is none for this kind of computer; set up a service in config.toml")?;
    let folder = default_folder().ok_or("no folder for downloads; set LOKI_HELPERS_DIR")?;
    Ok((helper, Store::new(folder)))
}

/// Bytes that are still to come. `None` when there is none for this computer.
pub fn bytes_missing(what: Part) -> Option<u64> {
    let (helper, store) = helper(what).ok()?;
    Some(match store.is_installed(&helper) {
        true => 0,
        // Never nothing, so that it is not taken for done.
        false => (helper.bytes().saturating_sub(store.bytes_here(&helper))).max(1),
    })
}

/// Parts that are turned on but cannot work yet.
pub fn missing(data_dir: &Path) -> Result<Vec<Part>, SettingError> {
    let config = HostConfig::look(data_dir)?;
    Ok([Part::Voice, Part::Hearing, Part::Memory]
        .into_iter()
        .filter(|part| part.is_built_in(&config) && bytes_missing(*part) != Some(0))
        .collect())
}

/// Fetches what is missing and turns it on. `progress` gets every new percent.
pub async fn fetch(data_dir: &Path, what: Part, progress: impl Fn(u64) + Sync) -> Outcome {
    let (helper, store) = helper(what)?;
    let all = helper.bytes().max(1);
    let last = AtomicU64::new(u64::MAX);
    let on_bytes = |here: u64| {
        let percent = here * 100 / all;
        if last.swap(percent, Ordering::Relaxed) != percent {
            progress(percent);
        }
    };
    store.install(&helper, on_bytes).await?;
    turn(data_dir, what, BUILT_IN)?;
    Ok(())
}

pub async fn install(data_dir: &Path, what: Part) -> Outcome {
    let missing = bytes_missing(what).unwrap_or_default();
    println!("Downloading {:.1} GB", missing as f64 / 1e9);
    let progress = |percent: u64| {
        if percent.is_multiple_of(5) {
            println!("{percent}%");
        }
    };
    fetch(data_dir, what, progress).await?;
    println!("Installed. {}", remote::when_it_counts(data_dir));
    Ok(())
}

pub async fn remove(data_dir: &Path, what: Part) -> Outcome {
    let (helper, store) = helper(what)?;
    // Another service that took its place stays.
    if what.is_built_in(&HostConfig::load(data_dir)?) {
        turn(data_dir, what, what.without())?;
    }
    store
        .remove(&helper)
        .await
        .map_err(|error| format!("{error}; stop Loki first if it is running"))?;
    println!("Removed.");
    Ok(())
}

pub fn turn(data_dir: &Path, what: Part, kind: &str) -> Result<(), SettingError> {
    let config = HostConfig::look(data_dir)?;
    let table = changed(
        what.table(&config),
        &Service::plain(kind),
        what.own_fields(),
    );
    change_table(data_dir, &what.to_string(), &table, None)
}

#[cfg(test)]
mod tests {
    use loki_server::{get_setting, set_setting};

    use super::*;

    #[test]
    fn turning_memory_off_and_on_keeps_how_much_it_recalls() {
        let folder = tempfile::tempdir().unwrap();
        let folder = folder.path();
        set_setting(folder, "memory.recall", "9").unwrap();
        for kind in ["off", "lexical"] {
            turn(folder, Part::Memory, kind).unwrap();
            assert_eq!(get_setting(folder, Some("memory.kind")).unwrap(), kind);
        }
        assert_eq!(get_setting(folder, Some("memory.recall")).unwrap(), "9");
        assert!(missing(folder).unwrap().is_empty());
    }
}
