//! Where conversations, traces and devices are kept. Core only knows this
//! interface; the adapters live in `loki-stores` and share one contract test.

use async_trait::async_trait;
use loki_protocol::{
    Conversation, Device, ErrorKind, Stage, StepDetail, TraceStep, TurnError, TurnStatus, TurnView,
    Usage,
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

/// Every method that writes does so completely or not at all.
#[async_trait]
pub trait Store: Send + Sync {
    /// Makes this process the only host of the data until [`Store::release`].
    /// Tools that only manage devices do not claim.
    async fn claim(&self) -> Result<(), StoreError>;
    async fn release(&self);

    /// Returns the existing empty conversation, if any, instead of piling them up.
    async fn create_conversation(&self) -> Result<Conversation, StoreError>;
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

/// Where a turn with this status was when it broke off.
pub(crate) fn stage_of(status: TurnStatus) -> Stage {
    match status {
        TurnStatus::Queued => Stage::Queue,
        TurnStatus::BuildingContext => Stage::Context,
        TurnStatus::CallingModel => Stage::Model,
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
