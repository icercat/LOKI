//! Slot implementations and the registry that picks them by `kind`.

mod anthropic;
mod built_in;
mod capabilities;
mod codex;
mod counter;
mod embed;
mod events;
mod exam;
mod hearing;
pub mod mcp;
pub use capabilities::capabilities;
pub mod omni;
mod onlook;
mod openai;
mod pictures;
mod probe;
pub use probe::probe_model;
mod recent;
mod registry;
pub mod residency;
mod scripted;
mod search;
mod speech;
mod tools;

pub use anthropic::{AnthropicCompatible, AnthropicConfig, AnthropicOnlooker};
pub use built_in::{
    BuiltInEmbedder, BuiltInEmbedderConfig, BuiltInSpeaker, BuiltInSpeakerConfig,
    BuiltInTranscriber, BuiltInTranscriberConfig,
};
pub use codex::{
    Backend, Codex, CodexConfig, CodexHearingConfig, CodexOnlooker, CodexProgram, CodexState,
    CodexTranscriber, KeptLogin, Login, LoginError, LoginSource, codex_state,
};
pub use counter::HeuristicCounter;
pub use embed::{Lexical, OpenAiEmbedder, OpenAiEmbedderConfig};
pub use exam::{ExamReport, exam_edition, hold_exam};
pub use hearing::{OpenAiTranscriber, OpenAiTranscriberConfig};
pub use onlook::{
    DIRECT as SCREEN_QUESTION, Eyes, OpenAiOnlooker, description as screen_description,
    score_screen,
};
pub use openai::{OpenAiCompatible, OpenAiConfig};
pub use pictures::{Picture, PictureError, Pictures, build_pictures, is_missing_from};
pub use recent::RecentMessages;
pub use registry::{
    ANTHROPIC, MemorySettings, OPENAI, SideJob, SlotError, Slots, VoiceSetting, build_eyes,
    build_hearing, build_onlooker, build_side_model, build_slots, build_voice, list_models,
};
pub use scripted::{Scripted, ScriptedConfig};
pub use search::{build_search, try_search};
pub use speech::{
    LlamaCppSpeaker, LlamaCppSpeakerConfig, OpenAiSpeaker, OpenAiSpeakerConfig, VoiceDenoise,
};
pub use tools::{
    AvatarStage, CommandsConfig, GONE, Offered, OnStage, Screens, ToolsConfig, Workshop,
    build_tools, is_deceiving, is_public, risk_of,
};

/// Context window and output reservation, using the same defaults as the
/// provider constructors. Codex reserves space without setting a wire limit.
pub fn default_token_limits(kind: &str) -> Option<(u32, u32)> {
    match kind {
        OPENAI => Some((openai::default_context(), openai::default_output())),
        ANTHROPIC => Some((anthropic::default_context(), anthropic::default_output())),
        "codex" => Some((codex::default_context(), codex::OUTPUT_TOKENS)),
        _ => None,
    }
}
