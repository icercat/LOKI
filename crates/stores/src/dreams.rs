//! What both adapters need to write down a dream.

use loki_core::StoreError;
use loki_protocol::{DreamKind, DreamReport};

/// A change that was carried out, ready to be recorded.
pub(crate) struct Change<'a> {
    pub kind: DreamKind,
    pub memory: String,
    pub other: Option<&'a String>,
    pub turn: Option<&'a String>,
    pub because: &'a str,
}

impl Change<'_> {
    pub fn count_in(&self, report: &mut DreamReport) {
        match self.kind {
            DreamKind::Added => report.added += 1,
            DreamKind::Merged => report.merged += 1,
            DreamKind::Conflict => report.conflicts += 1,
        }
    }
}

pub(crate) fn kind_name(kind: DreamKind) -> &'static str {
    match kind {
        DreamKind::Added => "added",
        DreamKind::Merged => "merged",
        DreamKind::Conflict => "conflict",
    }
}

pub(crate) fn kind_named(name: &str) -> Result<DreamKind, StoreError> {
    match name {
        "added" => Ok(DreamKind::Added),
        "merged" => Ok(DreamKind::Merged),
        "conflict" => Ok(DreamKind::Conflict),
        _ => Err(StoreError::Corrupt(format!("dream change {name}"))),
    }
}
