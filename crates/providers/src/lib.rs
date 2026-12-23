//! Slot implementations and the registry that picks them by `kind`.

mod counter;
mod embed;
mod hearing;
mod onlook;
mod openai;
mod recent;
mod registry;
mod scripted;
mod speech;
mod tools;

pub use counter::HeuristicCounter;
pub use embed::{Lexical, OpenAiEmbedder, OpenAiEmbedderConfig};
pub use hearing::{OpenAiTranscriber, OpenAiTranscriberConfig};
pub use onlook::OpenAiOnlooker;
pub use openai::{OpenAiCompatible, OpenAiConfig, list_models};
pub use recent::RecentMessages;
pub use registry::{
    MemorySettings, SlotError, Slots, VoiceSetting, build_hearing, build_onlooker, build_slots,
    build_voice,
};
pub use scripted::{Scripted, ScriptedConfig};
pub use speech::{LlamaCppSpeaker, LlamaCppSpeakerConfig, OpenAiSpeaker, OpenAiSpeakerConfig};
pub use tools::{AvatarStage, OnStage, ToolsConfig, build_tools, is_public};
