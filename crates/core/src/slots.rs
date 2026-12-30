//! The stable slot interfaces. Each is chosen by `kind` in the config file and
//! every implementation must pass the shared contract tests in `loki-providers`.

use std::time::Duration;

use async_trait::async_trait;
use futures::stream::BoxStream;
use loki_protocol::{FileChange, Risk, Usage, Verdict};
use serde_json::Value;
use thiserror::Error;

pub type ModelStream = BoxStream<'static, Result<ModelEvent, ModelError>>;

/// Private input to a single accepted turn. Never part of ModelRequest,
/// conversation history, tool handover, or the diagnostic wire request.
pub struct OmniInput {
    pub audio: Option<String>,
    pub image: Option<String>,
    pub speak: bool,
}

#[async_trait]
pub trait ModelProvider: Send + Sync {
    fn descriptor(&self) -> ModelDescriptor;

    async fn health(&self) -> Result<ModelHealth, ModelError>;

    /// The request without credentials or private Omni input.
    /// Core records it before calling, so failed calls are visible too.
    fn wire_request(&self, request: &ModelRequest) -> WireRequest;

    /// Dropping the stream cancels the upstream request.
    async fn stream_chat(&self, request: ModelRequest) -> Result<ModelStream, ModelError>;

    fn supports_omni(&self) -> bool {
        false
    }

    /// Only a provider with a pinned local destination may opt in.
    async fn stream_omni(
        &self,
        _request: ModelRequest,
        _turn_id: &str,
        _input: OmniInput,
    ) -> Result<ModelStream, ModelError> {
        Err(ModelError::Unreachable {
            detail: "目前的模型不支援本機 Omni 輸入。".into(),
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelDescriptor {
    pub kind: String,
    pub model: String,
    pub context_tokens: u32,
    /// Room kept free for the reply when the prompt is built.
    pub max_output_tokens: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModelHealth {
    /// `None` when the service cannot list its models.
    pub model_available: Option<bool>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct WireRequest {
    pub endpoint: String,
    pub body: Value,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ModelRequest {
    pub messages: Vec<ModelMessage>,
    /// What the model may ask for. Empty when it may only talk.
    pub tools: Vec<ToolSpec>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelMessage {
    pub role: Role,
    pub content: String,
    /// Only on assistant messages that asked for tools.
    pub tool_calls: Vec<ToolCall>,
    /// Only on tool messages: the call this answers.
    pub tool_call_id: Option<String>,
    /// The same message as the service wrote it, for the service only. It can
    /// be left out, but never changed.
    pub original: Option<Value>,
}

impl ModelMessage {
    pub fn new(role: Role, content: impl Into<String>) -> Self {
        Self {
            role,
            content: content.into(),
            tool_calls: Vec::new(),
            tool_call_id: None,
            original: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    /// JSON as the model wrote it, which may be broken.
    pub arguments: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    System,
    User,
    Assistant,
    Tool,
}

impl Role {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::User => "user",
            Self::Assistant => "assistant",
            Self::Tool => "tool",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum ModelEvent {
    TextDelta(String),
    /// Model thinking. Kept in the trace, never part of the reply or later prompts.
    ReasoningDelta(String),
    /// Whole, never in pieces. Several may come before `Completed`.
    ToolCall(ToolCall),
    /// The whole message, when the service wants it back with the results of
    /// its calls. Goes into `ModelMessage::original`.
    Original(Value),
    /// Exactly once, always last on success.
    Completed {
        finish: FinishReason,
        usage: Option<Usage>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FinishReason {
    Stop,
    Length,
    Other(String),
}

impl FinishReason {
    pub fn as_str(&self) -> &str {
        match self {
            Self::Stop => "stop",
            Self::Length => "length",
            Self::Other(other) => other,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimeoutPhase {
    Connect,
    FirstToken,
    Idle,
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ModelError {
    #[error("{detail}")]
    Unreachable { detail: String },
    #[error("the service rejected the API key")]
    Unauthorized,
    #[error("too many requests{}", retry_after.map(|d| format!(", retry after {}s", d.as_secs())).unwrap_or_default())]
    RateLimited { retry_after: Option<Duration> },
    #[error("timed out ({phase:?})")]
    TimedOut { phase: TimeoutPhase },
    /// The model cannot use tools; asking again without them may work.
    #[error("the model does not support tools")]
    ToolsUnsupported,
    #[error("HTTP {status}")]
    Rejected { status: u16, body: String },
    #[error("{detail}")]
    InvalidResponse { detail: String },
    #[error("{detail}")]
    Interrupted { detail: String },
}

#[async_trait]
pub trait ContextBuilder: Send + Sync {
    async fn build(&self, input: ContextInput) -> Result<BuiltContext, ContextError>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredMessage {
    pub id: String,
    pub position: u32,
    pub role: Role,
    pub content: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContextInput {
    pub system_prompt: String,
    /// Oldest first. Excludes the new message.
    pub history: Vec<StoredMessage>,
    pub user_message: String,
    /// Best match first. Left out when there is no room.
    pub memories: Vec<MemoryNote>,
    pub budget_tokens: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MemoryNote {
    pub id: String,
    pub text: String,
    /// The day it was made, as `2026-12-24`.
    pub day: String,
    /// Where it was said, when that was in this same conversation.
    pub position: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuiltContext {
    pub messages: Vec<ModelMessage>,
    /// Ids of the history messages that made it in, oldest first.
    pub included: Vec<String>,
    pub omitted: u32,
    /// Ids of the memories that made it in.
    pub remembered: Vec<String>,
    pub estimated_tokens: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ContextError {
    #[error("the message needs about {estimated} tokens, but only {budget} fit")]
    MessageTooLong { estimated: u32, budget: u32 },
    /// For example a remote implementation that is down.
    #[error("{detail}")]
    Failed { detail: String },
}

/// Local and infallible by design; never a remote call.
pub trait TokenCounter: Send + Sync {
    fn count(&self, text: &str) -> u32;
}

#[derive(Debug, Clone, PartialEq)]
pub struct ToolSpec {
    pub name: String,
    /// For the model: what it does and when to use it.
    pub description: String,
    /// A JSON Schema object.
    pub parameters: Value,
}

/// What the model gets to read of one result at most. The rest is cut off.
pub const MAX_RESULT_CHARS: usize = 6_000;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ToolOutput {
    pub text: String,
    /// An action for the avatar to play.
    pub play: Option<String>,
}

impl From<String> for ToolOutput {
    fn from(text: String) -> Self {
        Self { text, play: None }
    }
}

/// Told to the model, which may then try something else.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("{0}")]
pub struct ToolError(pub String);

/// A command as it will run, for whoever decides about it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Proposal {
    pub command: String,
    pub folder: String,
    /// The model's own words.
    pub reason: String,
    /// Which shell reads it, on which system.
    pub shell: String,
    /// Set when the user must be asked every time.
    pub risk: Option<Risk>,
}

impl Proposal {
    /// The arguments of the call, saying exactly what was checked.
    pub fn arguments(&self, mut written: Value) -> Value {
        if let Some(fields) = written.as_object_mut() {
            for (name, value) in [
                ("command", &self.command),
                ("folder", &self.folder),
                ("reason", &self.reason),
            ] {
                fields.insert(name.into(), value.as_str().into());
            }
        }
        written
    }
}

/// A change to a file as it will be made, for the user to decide about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    pub shown: FileChange,
    /// Whether a yes for a while covers it. Not when the file later runs by
    /// itself, because then this is the last time anybody looks.
    pub may_last: bool,
    /// What [`Tool::call`] gets instead of the model's own arguments, so that a
    /// tool can tell whether the file is still the one that was shown.
    pub arguments: Value,
}

/// What has to happen before a call may run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Permission {
    Free,
    /// The user says yes, each time.
    User,
    /// The user says yes, each time, and the app hands over a picture of the
    /// screen with it. [`Tool::look`] gets it.
    Screen,
    /// The user says yes, once or to all changes of files for a while.
    Change(Change),
    /// Two locks: the user says yes, once or for a while, and the reviewer
    /// does not say no.
    Both(Proposal),
}

#[async_trait]
pub trait Tool: Send + Sync {
    /// `None` while the tool is of no use, for example without an avatar.
    fn spec(&self) -> Option<ToolSpec>;

    /// Anything that changes or reaches beyond Loki's own data asks. An error
    /// goes back to the model, and nobody is asked.
    fn permission(&self, _arguments: &Value) -> Result<Permission, ToolError> {
        Ok(Permission::Free)
    }

    /// Optional details shown and recorded for [`Permission::User`] requests.
    /// [`Tool::call`] still receives the original arguments.
    fn approval_details(&self, _arguments: &Value) -> Option<Value> {
        None
    }

    /// Dropping the future cancels the call.
    async fn call(&self, arguments: Value) -> Result<ToolOutput, ToolError>;

    /// Instead of [`Tool::call`] after [`Permission::Screen`]. The picture is a
    /// JPEG as the app sent it, so anything at all.
    async fn look(&self, _arguments: Value, _picture: Vec<u8>) -> Result<ToolOutput, ToolError> {
        Err(ToolError("this tool does not look at the screen".into()))
    }
}

/// What a reviewer gets to see. Never a web page, a file or a command's output,
/// where someone else's words could talk it into something.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Case {
    /// The user's latest messages in this conversation, oldest first.
    pub said: Vec<String>,
    pub proposal: Proposal,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Opinion {
    pub verdict: Verdict,
    /// One sentence for the user.
    pub why: String,
}

/// The second lock: judges a command on its own, apart from the conversation.
#[async_trait]
pub trait Reviewer: Send + Sync {
    /// The model that judges.
    fn name(&self) -> String;

    async fn review(&self, case: &Case) -> Result<Opinion, ModelError>;
}

/// Something a search found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hit {
    pub title: String,
    pub url: String,
    /// What the page says about it, as plain text.
    pub text: String,
    /// The day it was published, as far as that is known.
    pub published: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("{0}")]
pub struct SearchError(pub String);

/// Searches the web.
#[async_trait]
pub trait Searcher: Send + Sync {
    /// The service that gets to see the question.
    fn name(&self) -> &str;

    /// Whether what a page says can never pass for another hit.
    fn keeps_hits_apart(&self) -> bool {
        true
    }

    /// Best first, `limit` at most. Nothing found is not an error.
    async fn search(&self, question: &str, limit: usize) -> Result<Vec<Hit>, SearchError>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Purpose {
    /// A question to search with.
    Query,
    /// Something to be found later.
    Document,
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("{0}")]
pub struct EmbedError(pub String);

/// Turns text into vectors that lie close together when the meaning does.
#[async_trait]
pub trait Embedder: Send + Sync {
    /// Vectors are only comparable under the same id.
    fn id(&self) -> String;

    /// Below this cosine similarity two texts have nothing to do with each other.
    fn min_score(&self) -> f32;

    /// One vector per text, in order, all of the same length.
    async fn embed(&self, texts: &[String], purpose: Purpose) -> Result<Vec<Vec<f32>>, EmbedError>;

    /// Gets ready ahead of the first question.
    async fn warm_up(&self) {}

    /// Lets go of whatever it runs.
    async fn rest(&self) {}
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Speech {
    pub audio: Vec<u8>,
    /// For example `audio/mpeg`.
    pub media_type: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("{0}")]
pub struct SpeakError(pub String);

/// Reads text aloud, a sentence or two at a time.
#[async_trait]
pub trait Speaker: Send + Sync {
    async fn speak(&self, text: &str) -> Result<Speech, SpeakError>;

    /// Called once when the host starts, for whatever takes long.
    async fn warm_up(&self) {}

    /// Called when the host stops.
    async fn rest(&self) {}
}

/// A short recording of someone talking.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recording {
    pub audio: Vec<u8>,
    /// For example `audio/wav`.
    pub media_type: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("{0}")]
pub struct HearError(pub String);

/// Writes down what is said.
#[async_trait]
pub trait Transcriber: Send + Sync {
    /// Empty when nothing was said.
    async fn transcribe(&self, recording: Recording) -> Result<String, HearError>;

    /// Called once when the host starts, for whatever takes long.
    async fn warm_up(&self) {}

    /// Called when the host stops.
    async fn rest(&self) {}
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Commentary {
    #[default]
    Normal,
    Helpful,
    Playful,
    Roast,
}

/// Older desktops stored and sent a single voice.
pub fn read_commentary<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Vec<Commentary>, D::Error> {
    #[derive(serde::Deserialize)]
    #[serde(untagged)]
    enum Selection {
        One(Commentary),
        Many(Vec<Commentary>),
    }
    let mut choices = Vec::new();
    match <Selection as serde::Deserialize>::deserialize(deserializer)? {
        Selection::One(style) => choices.push(style),
        Selection::Many(styles) => {
            for style in styles {
                if !choices.contains(&style) {
                    choices.push(style);
                }
            }
        }
    }
    if choices.is_empty() {
        choices.push(Commentary::Normal);
    }
    Ok(choices)
}

/// The selected host may restrict which bundled game notes remain available.
/// Only trusted bundled reference text is eligible for automatic screen use.
#[derive(Default, Debug, Clone, PartialEq, Eq)]
pub struct GameGuide {
    pub story: String,
    pub portraits: String,
    pub draws: String,
}

/// What is on the screen right now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Glimpse {
    pub game_title: String,
    pub guide: Option<GameGuide>,
    pub lively: bool,
    pub threshold: Option<u32>,
    pub audience: Option<String>,
    pub commentary: Vec<Commentary>,
    pub game: bool,
    pub jpeg: Vec<u8>,
    /// Recent remarks, oldest first, so they are not made again.
    pub said: Vec<String>,
}

/// Structured diagnostics never contain an image, private reasoning or a discarded answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ScreenDecision {
    #[default]
    Legacy,
    Answered,
    Empty,
    ThinkingOnly,
    InvalidFormat,
    BelowThreshold,
    Duplicate,
    Unconfirmed,
    NoEvent,
    Changed,
    Late,
    Disabled,
    Unchanged,
    Failed,
    Unfocused,
    QuotedText,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, Default)]
#[serde(default)]
pub struct ScreenReport {
    /// Evidence returned by a paired host, only after its model service responded.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub receipt: Option<ScreenReceipt>,
    pub remark: Option<String>,
    pub decision: ScreenDecision,
    pub score: Option<u32>,
    pub threshold: Option<u32>,
    pub characters: Option<usize>,
}

/// A short content identifier for matching a capture to its server receipt.
pub fn picture_id(jpeg: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    hex::encode(&Sha256::digest(jpeg)[..8])
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct ScreenReceipt {
    #[serde(default)]
    pub picture_id: Option<String>,
    pub model: String,
    pub jpeg_bytes: usize,
    pub model_ms: u64,
}

impl ScreenReport {
    pub fn answered(text: String) -> Self {
        Self {
            characters: Some(text.chars().count()),
            remark: Some(text),
            decision: ScreenDecision::Answered,
            ..Self::default()
        }
    }
    pub fn quiet(decision: ScreenDecision) -> Self {
        Self {
            decision,
            ..Self::default()
        }
    }
}

/// Looks at the screen now and then, and mostly keeps quiet.
#[async_trait]
pub trait Onlooker: Send + Sync {
    /// A direct request always needs a visible answer, even on a familiar screen.
    async fn describe_screen(&self, jpeg: &[u8]) -> Result<ScreenReport, ModelError>;

    /// Explain a filtered reply without sharing the discarded text.
    async fn observe(&self, glimpse: &Glimpse) -> Result<ScreenReport, ModelError>;
    async fn remark(&self, glimpse: &Glimpse) -> Result<Option<String>, ModelError> {
        Ok(self.observe(glimpse).await?.remark)
    }
}
