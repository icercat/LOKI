//! Loki's core: the swappable slots, the turn pipeline, the trace and the storage interface.
//! Knows nothing about model vendors, databases or network frameworks.

pub mod attention;
mod components;
mod dream;
pub mod engine;
pub mod games;
pub mod knowledge;
pub mod memory;
mod once;
mod review;
pub mod slots;
pub mod store;

pub use engine::{
    DreamError, Dreamer, Engine, EngineError, EngineSettings, Event, Guard, Origin, Parts, Reply,
    Snapshot, Trusts,
};
pub use memory::Memories;
pub use once::spoken_japanese;
pub use review::{ModelReviewer, REVIEW_RULES};
pub use store::{Knowledge, Store, StoreError};

use std::time::{SystemTime, UNIX_EPOCH};

pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_millis() as i64)
}

pub fn new_id() -> String {
    uuid::Uuid::now_v7().to_string()
}
