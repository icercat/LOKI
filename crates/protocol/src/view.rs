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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "snake_case")]
pub enum ToolOutcome {
    Done,
    Failed,
    /// The user said no.
    Denied,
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
    pub pending: Option<ToolRequest>,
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
        estimated_tokens: u32,
        budget_tokens: u32,
    },
    ModelCalled {
        slot: String,
        model: String,
        endpoint: String,
        body: serde_json::Value,
    },
    FirstToken {
        reasoning: bool,
    },
    ToolRequested {
        call: ToolRequest,
        needs_approval: bool,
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
}
