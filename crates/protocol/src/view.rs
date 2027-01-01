use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct Conversation {
    pub id: String,
    /// Empty until the first message arrives.
    pub title: String,
    #[ts(type = "number")]
    pub created_at: i64,
    #[ts(type = "number")]
    pub updated_at: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "snake_case")]
pub enum TurnStatus {
    Queued,
    BuildingContext,
    CallingModel,
    Streaming,
    /// A tool the model asked for waits for the user's yes or no.
    AwaitingApproval,
    /// A reviewer looks at a command before it runs.
    Reviewing,
    RunningTool,
    Completed,
    Failed,
    Cancelled,
}

impl TurnStatus {
    pub fn is_terminal(self) -> bool {
        matches!(self, Self::Completed | Self::Failed | Self::Cancelled)
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::BuildingContext => "building_context",
            Self::CallingModel => "calling_model",
            Self::Streaming => "streaming",
            Self::AwaitingApproval => "awaiting_approval",
            Self::Reviewing => "reviewing",
            Self::RunningTool => "running_tool",
            Self::Completed => "completed",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "queued" => Self::Queued,
            "building_context" => Self::BuildingContext,
            "calling_model" => Self::CallingModel,
            "streaming" => Self::Streaming,
            "awaiting_approval" => Self::AwaitingApproval,
            "reviewing" => Self::Reviewing,
            "running_tool" => Self::RunningTool,
            "completed" => Self::Completed,
            "failed" => Self::Failed,
            "cancelled" => Self::Cancelled,
            _ => return None,
        })
    }
}

/// Where a turn was when it stopped.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    Queue,
    Context,
    Model,
    Stream,
    Tool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "snake_case")]
pub enum ErrorKind {
    Unreachable,
    Unauthorized,
    RateLimited,
    TimedOut,
    /// The account has nothing left to pay with.
    Unpaid,
    Rejected,
    ToolsUnsupported,
    InvalidResponse,
    Interrupted,
    MessageTooLong,
    ContextFailed,
    HostStopped,
    /// The host itself broke off, for example because the disk is full.
    HostFailed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct TurnError {
    pub kind: ErrorKind,
    pub stage: Stage,
    /// Technical detail, safe to show. Never contains credentials.
    pub detail: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct Usage {
    pub prompt_tokens: u32,
    pub output_tokens: u32,
}

/// A tool the model wants to use, and what it wants to pass.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ToolRequest {
    pub call_id: String,
    pub name: String,
    pub arguments: serde_json::Value,
}

/// What a tool wants to do to a file, before it does it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct FileChange {
    pub path: String,
    pub is_new: bool,
    /// The changed lines with a few around them. Each line starts with `+`,
    /// `-` or a space; a line `@` parts places that lie apart.
    pub diff: String,
    pub added: u32,
    pub removed: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "snake_case")]
pub enum ToolOutcome {
    Done,
    Failed,
    /// The user said no.
    Denied,
    /// The reviewer said no.
    Blocked,
}

/// Why a command is asked about every single time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "snake_case")]
pub enum Risk {
    /// Deletes or overwrites.
    Deletes,
    /// Needs administrator rights, or changes the system.
    Admin,
    Installs,
    /// Sends something out, or fetches it.
    Network,
    /// Reads keys or passwords.
    Secrets,
    /// Runs something that cannot be read off the command itself.
    Hidden,
    /// Touches Loki's own data.
    Own,
    /// Nothing known against it, but not on the list of everyday commands.
    Unfamiliar,
}

/// A tool request that waits for the user.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct Question {
    #[serde(flatten)]
    pub call: ToolRequest,
    pub risk: Option<Risk>,
    /// Why the reviewer left it to the user. Empty when it gave no answer.
    pub doubt: Option<String>,
    /// Whether a yes may cover what follows for a while.
    pub may_last: bool,
    /// Only when a file would be changed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub change: Option<FileChange>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "snake_case")]
pub enum Answer {
    No,
    Once,
    /// Yes, and to what follows for a while.
    Lasting,
    /// Not asked, because an earlier yes still held.
    Standing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    Allow,
    /// The user should decide.
    Ask,
    Deny,
}

/// Something Loki was asked to keep.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct Memory {
    pub id: String,
    pub text: String,
    #[ts(type = "number")]
    pub created_at: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "snake_case")]
pub enum DreamKind {
    /// Something the user said that was worth keeping.
    Added,
    /// Several memories became one.
    Merged,
    /// Two memories cannot both be true. Nothing was changed.
    Conflict,
}

/// One thing dreaming did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct DreamChange {
    pub id: String,
    pub kind: DreamKind,
    #[ts(type = "number")]
    pub at: i64,
    /// The new memory, or the first of two that disagree.
    pub memory: Memory,
    /// What it replaced, or the other one of the two.
    pub others: Vec<Memory>,
    /// The user's own words, or what does not fit together.
    pub because: String,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct DreamReport {
    pub added: u32,
    pub merged: u32,
    pub conflicts: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct RecalledMemory {
    pub text: String,
    pub score: f32,
    #[ts(type = "number")]
    pub created_at: i64,
}

/// One attempt at answering one user message. Attempts that share a
/// `position` answer the same message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct TurnView {
    pub id: String,
    pub conversation_id: String,
    pub position: u32,
    pub attempt: u32,
    pub status: TurnStatus,
    pub user_text: String,
    pub reply_text: String,
    pub device: String,
    pub error: Option<TurnError>,
    pub usage: Option<Usage>,
    /// Set while `status` is `awaiting_approval`.
    #[serde(default)]
    pub pending: Option<Question>,
    #[ts(type = "number")]
    pub created_at: i64,
    #[ts(type = "number | null")]
    pub finished_at: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct TraceStep {
    pub turn_id: String,
    pub seq: u32,
    /// Milliseconds since the host accepted the message.
    #[ts(type = "number")]
    pub elapsed_ms: i64,
    pub detail: StepDetail,
}

/// Counts only. The summary itself is visible in the normal request trace.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ContextCompression {
    pub messages: u32,
    pub before_tokens: u32,
    pub after_tokens: u32,
    pub reused: bool,
    pub sampled: bool,
    /// A fixed diagnostic code for an extractive fallback, never a server response.
    pub fallback: Option<String>,
    /// Extra usage this turn, absent on a cache hit or if not reported.
    pub usage: Option<Usage>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum StepDetail {
    Received {
        device: String,
    },
    MemoryRecalled {
        /// Which embedder compared them.
        source: String,
        items: Vec<RecalledMemory>,
        /// The reply goes on without memories when they cannot be searched.
        error: Option<String>,
    },
    ContextBuilt {
        included: u32,
        omitted: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        compression: Option<ContextCompression>,
        estimated_tokens: u32,
        budget_tokens: u32,
    },
    ModelCalled {
        slot: String,
        model: String,
        endpoint: String,
        /// After the first request of a turn, `{"as_before": n}` in a list stands
        /// for n entries that are where and what they were in the one before.
        body: serde_json::Value,
    },
    FirstToken {
        reasoning: bool,
    },
    ToolRequested {
        call: ToolRequest,
        needs_approval: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        change: Option<FileChange>,
    },
    ToolAnswered {
        call_id: String,
        answer: Answer,
        /// Who answered. Empty when an earlier yes still held.
        device: String,
    },
    ToolReviewed {
        call_id: String,
        verdict: Verdict,
        why: String,
        /// The model that judged. Empty when there was none.
        reviewer: String,
    },
    ToolFinished {
        call_id: String,
        outcome: ToolOutcome,
        output: String,
    },
    Completed {
        finish: String,
        usage: Option<Usage>,
        reply: String,
        reasoning: String,
    },
    Failed {
        error: TurnError,
        /// What the model service answered, truncated to 64 KB.
        response: Option<String>,
        reasoning: String,
    },
    Cancelled {
        stage: Stage,
        reasoning: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct Device {
    pub id: String,
    pub name: String,
    #[ts(type = "number")]
    pub created_at: i64,
    #[ts(type = "number | null")]
    pub last_seen_at: Option<i64>,
    pub online: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "snake_case")]
pub enum ModelState {
    Ready,
    ModelMissing,
    Unreachable,
    Unauthorized,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct HostStatus {
    pub host_name: String,
    pub version: String,
    pub model_slot: String,
    pub model: String,
    pub model_state: ModelState,
    pub context_tokens: u32,
    /// Whether replies can be read aloud.
    #[serde(default)]
    pub can_speak: bool,
    /// Whether recordings are understood.
    #[serde(default)]
    pub can_hear: bool,
    /// How full the graphics card is, where that can be known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub vram: Option<Vram>,
}

/// The memory of the graphics card, in megabytes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct Vram {
    pub card: String,
    pub used_mb: u32,
    pub total_mb: u32,
}
