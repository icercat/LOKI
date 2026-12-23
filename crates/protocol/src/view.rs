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
}
