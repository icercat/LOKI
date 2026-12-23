//! Slot implementations and the registry that picks them by `kind`.

mod counter;
mod openai;
mod recent;
mod registry;
mod scripted;

pub use counter::HeuristicCounter;
pub use openai::{OpenAiCompatible, OpenAiConfig, list_models};
pub use recent::RecentMessages;
pub use registry::{SlotError, Slots, build_slots};
pub use scripted::{Scripted, ScriptedConfig};
