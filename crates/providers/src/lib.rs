//! Slot implementations and the registry that picks them by `kind`.

mod counter;
mod embed;
mod openai;
mod recent;
mod registry;
mod scripted;
mod tools;

pub use counter::HeuristicCounter;
pub use embed::{Lexical, OpenAiEmbedder, OpenAiEmbedderConfig};
pub use openai::{OpenAiCompatible, OpenAiConfig, list_models};
pub use recent::RecentMessages;
pub use registry::{MemorySettings, SlotError, Slots, build_slots};
pub use scripted::{Scripted, ScriptedConfig};
pub use tools::{AvatarStage, OnStage, ToolsConfig, build_tools, is_public};
