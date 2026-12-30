//! Where conversations, traces and devices are kept. Core only knows this
//! interface; the adapters live in `loki-stores` and share one contract test.

use async_trait::async_trait;
use loki_protocol::{
    Conversation, Device, DreamChange, DreamReport, ErrorKind, Stage, StepDetail, TraceStep,
    TurnError, TurnStatus, TurnView, Usage,
};
use sha2::{Digest, Sha256};
use thiserror::Error;

use crate::slots::StoredMessage;

const TITLE_CHARS: usize = 28;

#[derive(Debug, Error)]
pub enum StoreError {
    #[error("database: {0}")]
    Database(String),
    #[error("[storage] {0}")]
    Config(String),
    #[error("stored data is not valid: {0}")]
    Corrupt(String),
    #[error("the database was created by a newer version of Loki")]
    TooNew,
    #[error("another Loki host is already using this database")]
    InUse,
    #[error("not found")]
    NotFound,
    #[error("only the latest failed or stopped reply can be retried")]
    NotRetryable,
}

pub struct NewTurn<'a> {
    pub turn_id: &'a str,
    pub conversation_id: &'a str,
    pub text: &'a str,
    pub device: &'a str,
}

pub struct Accepted {
    pub turn: TurnView,
    /// False when the same `turn_id` had already been accepted.
    pub is_new: bool,
}

/// How a turn ended.
pub struct Outcome<'a> {
    pub status: TurnStatus,
    pub reply: &'a str,
    pub error: Option<&'a TurnError>,
    pub usage: Option<Usage>,
}

pub struct NewMemory<'a> {
    pub text: &'a str,
    /// The exchange it retells, or `None` for something Loki was asked to keep.
    pub turn_id: Option<&'a str>,
    pub vector: Option<Vector<'a>>,
}

#[derive(Clone, Copy)]
pub struct Vector<'a> {
    pub embedder: &'a str,
    pub values: &'a [f32],
}

#[derive(Debug, Clone, PartialEq)]
pub struct StoredMemory {
    pub id: String,
    pub text: String,
    /// Conversation and position of the exchange it retells.
    pub place: Option<(String, u32)>,
    pub created_at: i64,
    /// Empty until it has been embedded.
    pub embedder: String,
    pub vector: Vec<f32>,
}

/// A reference note. It has no conversation, embedding or memory lifetime.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Knowledge {
    pub id: String,
    pub text: String,
    pub source: String,
    pub created_at: i64,
}

/// One message, in the user's own words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Said {
    pub turn_id: String,
    pub text: String,
    pub at: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LastDream {
    pub at: i64,
    /// Messages up to this moment have been gone through.
    pub heard_until: i64,
}

/// What a dream wants to change. Never deletes anything.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NewChange {
    Add {
        text: String,
        /// The message that says it, and the words that do.
        turn_id: String,
        quote: String,
        at: i64,
    },
    Merge {
        text: String,
        originals: Vec<String>,
    },
    Conflict {
        one: String,
        other: String,
        why: String,
    },
}

pub fn vector_to_bytes(values: &[f32]) -> Vec<u8> {
    values
        .iter()
        .flat_map(|value| value.to_le_bytes())
        .collect()
}

pub fn vector_from_bytes(bytes: &[u8]) -> Vec<f32> {
    bytes
        .as_chunks()
        .0
        .iter()
        .map(|chunk| f32::from_le_bytes(*chunk))
        .collect()
}

/// Every method that writes does so completely or not at all.
#[async_trait]
pub trait Store: Send + Sync {
    /// Changes from other connections to a shared user library, if any.
    fn external_revision(&self) -> Option<u64> {
        None
    }

    /// Makes this process the only host of the data until [`Store::release`].
    /// Tools that only manage devices do not claim.
    async fn claim(&self) -> Result<(), StoreError>;
    async fn release(&self);

    /// Returns the existing empty conversation, if any, instead of piling them up.
    async fn create_conversation(&self) -> Result<Conversation, StoreError>;
    /// Append a completed desktop remark, atomically creating its own conversation if necessary.
    async fn append_remark(
        &self,
        id: &str,
        device: &str,
        line: &str,
    ) -> Result<Accepted, StoreError>;
    async fn conversation(&self, id: &str) -> Result<Conversation, StoreError>;
    /// Most recently used first.
    async fn conversations(&self) -> Result<Vec<Conversation>, StoreError>;
    async fn delete_conversation(&self, id: &str) -> Result<(), StoreError>;

    /// Saves the message, its turn and the first trace step.
    async fn accept_turn(&self, new: &NewTurn<'_>) -> Result<Accepted, StoreError>;
    /// Only the last turn of a conversation, and only after it failed or was stopped.
    async fn accept_retry(
        &self,
        turn_id: &str,
        retry_of: &str,
        device: &str,
    ) -> Result<Accepted, StoreError>;
    async fn turn(&self, id: &str) -> Result<TurnView, StoreError>;
    async fn turns(&self, conversation_id: &str) -> Result<Vec<TurnView>, StoreError>;
    async fn next_queued(&self, conversation_id: &str) -> Result<Option<TurnView>, StoreError>;
    /// Every turn that has not ended.
    async fn unfinished(&self) -> Result<Vec<TurnView>, StoreError>;
    async fn set_status(&self, turn_id: &str, status: TurnStatus) -> Result<(), StoreError>;
    /// Keeps a partial reply so a crash loses at most the last moment.
    async fn save_partial(&self, turn_id: &str, text: &str) -> Result<(), StoreError>;
    /// Saves the reply, the final status and the last trace step.
    async fn finish_turn(
        &self,
        turn_id: &str,
        outcome: &Outcome<'_>,
        last_step: StepDetail,
    ) -> Result<(TurnView, TraceStep), StoreError>;
    async fn add_step(&self, turn: &TurnView, detail: StepDetail) -> Result<TraceStep, StoreError>;
    async fn trace(&self, turn_id: &str) -> Result<Vec<TraceStep>, StoreError>;
    /// What the model may see for a turn at `position`: every earlier user
    /// message, and earlier replies that finished. Ordered by position, so a
    /// message queued behind this one never leaks in.
    async fn history_before(
        &self,
        conversation_id: &str,
        position: u32,
    ) -> Result<Vec<StoredMessage>, StoreError>;

    /// Independent of personal memory. Oldest first, then by id.
    async fn knowledge(&self) -> Result<Vec<Knowledge>, StoreError>;
    /// Count only new, byte-for-byte distinct texts. The first source wins.
    async fn add_knowledge(&self, source: &str, texts: &[String]) -> Result<usize, StoreError>;
    async fn remove_knowledge(&self, id: &str) -> Result<bool, StoreError>;
    /// Move a visible fact, including when its text is already in knowledge.
    /// Missing, superseded and turn-backed memories return false.
    async fn move_to_knowledge(&self, memory_id: &str, source: &str) -> Result<bool, StoreError>;
    /// Install the bundled notes and migrate exact fact matches once per database.
    async fn seed_knowledge(&self, groups: &[(String, Vec<String>)]) -> Result<(), StoreError>;

    /// Deleting the exchange's conversation deletes the memory too. Retelling an
    /// exchange twice, or one that is gone, saves nothing and returns `None`.
    async fn add_memory(&self, new: &NewMemory<'_>) -> Result<Option<StoredMemory>, StoreError>;
    async fn memories(&self) -> Result<Vec<StoredMemory>, StoreError>;
    async fn set_vector(&self, id: &str, vector: Vector<'_>) -> Result<(), StoreError>;
    async fn delete_memory(&self, id: &str) -> Result<(), StoreError>;
    /// Finished exchanges that no memory retells yet, oldest first. Those that
    /// used a tool are left out: what a tool said then is looked up again, and
    /// an old time or web page would pass for the present one.
    async fn unremembered(
        &self,
        limit: u32,
        include_remarks: bool,
    ) -> Result<Vec<TurnView>, StoreError>;

    async fn last_dream(&self) -> Result<Option<LastDream>, StoreError>;
    /// What the user said after `since`, oldest first.
    async fn said_since(&self, since: i64, limit: u32) -> Result<Vec<Said>, StoreError>;
    /// Pairs of memories to leave alone: those that already count as disagreeing,
    /// and those the user took apart.
    async fn kept_apart(&self) -> Result<Vec<(String, String)>, StoreError>;
    /// Leaves out changes to what is gone by now, and reports the rest.
    async fn save_dream(
        &self,
        heard_until: i64,
        changes: &[NewChange],
    ) -> Result<DreamReport, StoreError>;
    /// What can still be undone, newest first.
    async fn dream_changes(&self, limit: u32) -> Result<Vec<DreamChange>, StoreError>;
    /// Takes back an added memory, brings back the ones that were merged, or
    /// lets two that disagree stand.
    async fn undo_change(&self, id: &str) -> Result<(), StoreError>;

    /// Returns the device and its token. Only the token's hash is stored.
    async fn add_device(&self, name: &str) -> Result<(Device, String), StoreError>;
    async fn devices(&self) -> Result<Vec<Device>, StoreError>;
    /// The device this token belongs to, unless it was revoked.
    async fn authenticate(&self, token: &str) -> Result<Option<Device>, StoreError>;
    async fn device_is_active(&self, id: &str) -> Result<bool, StoreError>;
    async fn revoke_device(&self, id: &str) -> Result<(), StoreError>;
}

/// Ends the turns that a previous run of the host never finished. Claim the
/// store first, or this would end another host's running turns.
pub async fn fail_unfinished(store: &dyn Store) -> Result<usize, StoreError> {
    let unfinished = store.unfinished().await?;
    for turn in &unfinished {
        let error = TurnError {
            kind: ErrorKind::HostStopped,
            stage: stage_of(turn.status),
            detail: "the host stopped before this reply finished".into(),
        };
        let outcome = Outcome {
            status: TurnStatus::Failed,
            reply: &turn.reply_text,
            error: Some(&error),
            usage: None,
        };
        let step = StepDetail::Failed {
            error: error.clone(),
            response: None,
            reasoning: String::new(),
        };
        store.finish_turn(&turn.id, &outcome, step).await?;
    }
    Ok(unfinished.len())
}

/// The same two always make the same pair.
pub fn pair(one: &str, other: &str) -> (String, String) {
    let (first, second) = if one <= other {
        (one, other)
    } else {
        (other, one)
    };
    (first.to_owned(), second.to_owned())
}

/// Where a turn with this status was when it broke off.
pub(crate) fn stage_of(status: TurnStatus) -> Stage {
    match status {
        TurnStatus::Queued => Stage::Queue,
        TurnStatus::BuildingContext => Stage::Context,
        TurnStatus::CallingModel => Stage::Model,
        TurnStatus::AwaitingApproval | TurnStatus::Reviewing | TurnStatus::RunningTool => {
            Stage::Tool
        }
        _ => Stage::Stream,
    }
}

/// A conversation is named after its first message.
pub fn title_from(text: &str) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= TITLE_CHARS {
        return line;
    }
    let mut title: String = line.chars().take(TITLE_CHARS).collect();
    title.push('…');
    title
}

/// 256 random bits. High entropy, so a plain hash is enough at rest.
pub fn new_token() -> String {
    let mut bytes = [0_u8; 32];
    getrandom::fill(&mut bytes).expect("the operating system provides randomness");
    format!("loki_{}", hex::encode(bytes))
}

pub fn hash_token(token: &str) -> String {
    hex::encode(Sha256::digest(token.as_bytes()))
}

#[cfg(test)]
mod tests {
    use super::title_from;

    #[test]
    fn titles_are_one_short_line() {
        assert_eq!(title_from("  明天\n提醒我 "), "明天 提醒我");
        let long = title_from(&"字".repeat(40));
        assert_eq!(long.chars().count(), 29);
        assert!(long.ends_with('…'));
    }
}
