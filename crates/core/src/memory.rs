//! What Loki remembers beyond the open conversation: facts it was asked to
//! keep, and every finished exchange, found again by meaning.

use std::{
    collections::HashMap,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use chrono::{Local, TimeZone};
use loki_protocol::{Memory, TurnView};
use tokio::sync::{Mutex, Notify, OnceCell};
use tokio_util::sync::CancellationToken;

use crate::{
    components::prose,
    slots::{EmbedError, Embedder, Purpose},
    store::{NewMemory, Store, StoreError, StoredMemory, Vector},
};

/// Long enough for a local model that has to load first.
const SEARCH_TIMEOUT: Duration = Duration::from_secs(8);
const EMBED_TIMEOUT: Duration = Duration::from_secs(60);
const BATCH: usize = 16;
const RETRY_AFTER: Duration = Duration::from_secs(60);
/// Embedding models read a few thousand tokens at most.
const USER_CHARS: usize = 500;
const REPLY_CHARS: usize = 1_000;
/// Up to this many, everything Loki was asked to keep comes to mind each time:
/// "what can I not eat" shares no word with "allergic to peanuts".
const ALWAYS_KNOWN: usize = 20;
/// The same thing said twice needs to be recalled once.
const SAME_SCORE: f32 = 0.98;

/// The host decides when there is room for background indexing and dreams.
/// Interactive recall and explicit saves never wait for this check.
#[async_trait::async_trait]
pub trait BackgroundBudget: Send + Sync {
    async fn ready(&self) -> bool;
}

#[derive(Debug, thiserror::Error)]
pub enum MemoryError {
    #[error("background indexing deferred")]
    Busy,
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error("embedding: {0}")]
    Embed(#[from] EmbedError),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Recalled {
    pub id: String,
    pub text: String,
    pub place: Option<(String, u32)>,
    pub created_at: i64,
    pub score: f32,
}

/// Holds every vector in memory: ten thousand of them take about 40 MB and are
/// searched in a few milliseconds, which works the same on any database.
pub struct Memories {
    store: Arc<dyn Store>,
    embedder: Arc<dyn Embedder>,
    budget: Option<Arc<dyn BackgroundBudget>>,
    limit: usize,
    loaded: OnceCell<()>,
    known: Mutex<HashMap<String, StoredMemory>>,
    more: Notify,
    remember_remarks: AtomicBool,
}

/// The day something happened, where this computer is.
pub fn day_of(at_ms: i64) -> String {
    Local
        .timestamp_millis_opt(at_ms)
        .single()
        .map_or_else(String::new, |time| time.format("%Y-%m-%d").to_string())
}

fn clip(text: &str, chars: usize) -> String {
    let mut clipped: String = text.chars().take(chars).collect();
    if clipped.len() < text.len() {
        clipped.push('…');
    }
    clipped
}

fn retell(turn: &TurnView) -> String {
    if turn.conversation_id.starts_with("remarks-") && turn.user_text.is_empty() {
        return format!(
            "Loki 先前看螢幕時的推測（未經使用者確認）：{}",
            clip(&turn.reply_text, REPLY_CHARS)
        );
    }
    format!(
        "User: {}\nAssistant: {}",
        clip(&turn.user_text, USER_CHARS),
        clip(&prose(&turn.reply_text), REPLY_CHARS)
    )
}

fn recalled(memory: &StoredMemory, score: f32) -> Recalled {
    Recalled {
        id: memory.id.clone(),
        text: memory.text.clone(),
        place: memory.place.clone(),
        created_at: memory.created_at,
        score,
    }
}

fn normalized(mut vector: Vec<f32>) -> Vec<f32> {
    let length = vector.iter().map(|value| value * value).sum::<f32>().sqrt();
    if length > 0.0 && length.is_finite() {
        vector.iter_mut().for_each(|value| *value /= length);
    }
    vector
}

/// Of normalized vectors, so the dot product is the cosine.
fn similarity(one: &[f32], other: &[f32]) -> f32 {
    if one.len() != other.len() {
        return 0.0;
    }
    one.iter().zip(other).map(|(a, b)| a * b).sum()
}

impl Memories {
    pub fn new(store: Arc<dyn Store>, embedder: Arc<dyn Embedder>, limit: usize) -> Self {
        Self {
            store,
            embedder,
            budget: None,
            limit,
            loaded: OnceCell::new(),
            known: Mutex::default(),
            more: Notify::new(),
            remember_remarks: AtomicBool::new(false),
        }
    }

    pub fn with_background_budget(mut self, budget: Arc<dyn BackgroundBudget>) -> Self {
        self.budget = Some(budget);
        self
    }

    pub(crate) async fn background_ready(&self) -> bool {
        match &self.budget {
            Some(budget) => budget.ready().await,
            None => true,
        }
    }

    /// Keep stored exchanges tied to their conversation. A disabled source is
    /// also excluded from the live cache's results, even after a restart.
    pub async fn set_remember_remarks(&self, enabled: bool) {
        let _guard = self.known.lock().await;
        self.remember_remarks.store(enabled, Ordering::Release);
        if enabled {
            self.more.notify_one();
        }
    }

    pub fn remember_remarks(&self) -> bool {
        self.remember_remarks.load(Ordering::Acquire)
    }

    fn included(&self, memory: &StoredMemory) -> bool {
        memory
            .place
            .as_ref()
            .is_none_or(|(id, _)| !id.starts_with("remarks-") || self.remember_remarks())
    }

    pub fn source(&self) -> String {
        self.embedder.id()
    }

    pub async fn warm_up(&self) {
        if self.background_ready().await {
            self.embedder.warm_up().await;
        }
    }

    pub async fn rest(&self) {
        self.embedder.rest().await;
    }

    async fn load(&self) -> Result<(), StoreError> {
        self.loaded
            .get_or_try_init(|| async {
                let stored = self.store.memories().await?;
                let mut known = self.known.lock().await;
                known.extend(stored.into_iter().map(|memory| (memory.id.clone(), memory)));
                Ok(())
            })
            .await
            .copied()
    }

    async fn embed(
        &self,
        texts: &[String],
        purpose: Purpose,
        limit: Duration,
    ) -> Result<Vec<Vec<f32>>, EmbedError> {
        let vectors = tokio::time::timeout(limit, self.embedder.embed(texts, purpose))
            .await
            .map_err(|_| EmbedError("the embedding service took too long".into()))??;
        if vectors.len() != texts.len() {
            return Err(EmbedError(format!(
                "expected {} vectors, got {}",
                texts.len(),
                vectors.len()
            )));
        }
        Ok(vectors.into_iter().map(normalized).collect())
    }

    /// Kept even when it cannot be embedded now; that is made up for later.
    pub async fn remember(&self, text: &str) -> Result<Memory, MemoryError> {
        self.load().await?;
        let texts = [text.to_owned()];
        let vector = self
            .embed(&texts, Purpose::Document, SEARCH_TIMEOUT)
            .await
            .inspect_err(|error| tracing::warn!(%error, "saved a memory without its vector"))
            .ok()
            .and_then(|vectors| vectors.into_iter().next());
        let embedder = self.embedder.id();
        let new = NewMemory {
            text,
            turn_id: None,
            vector: vector.as_deref().map(|values| Vector {
                embedder: &embedder,
                values,
            }),
        };
        let saved = self
            .store
            .add_memory(&new)
            .await?
            .ok_or(StoreError::NotFound)?;
        let memory = Memory {
            id: saved.id.clone(),
            text: saved.text.clone(),
            created_at: saved.created_at,
        };
        self.known.lock().await.insert(saved.id.clone(), saved);
        self.more.notify_one();
        Ok(memory)
    }

    /// Save facts without waiting for the embedding service. The normal catch-up
    /// worker indexes them in batches. Retrying after a storage error skips saved rows.
    pub async fn import_facts(&self, texts: &[String]) -> Result<usize, StoreError> {
        self.load().await?;
        let mut known = self.known.lock().await;
        let mut added = 0;
        for text in texts {
            if known.values().any(|m| m.place.is_none() && m.text == *text) {
                continue;
            }
            let new = NewMemory {
                text,
                turn_id: None,
                vector: None,
            };
            let saved = self
                .store
                .add_memory(&new)
                .await?
                .ok_or(StoreError::NotFound)?;
            known.insert(saved.id.clone(), saved);
            self.more.notify_one();
            added += 1;
        }
        Ok(added)
    }

    pub async fn forget(&self, id: &str) -> Result<(), StoreError> {
        self.store.delete_memory(id).await?;
        self.known.lock().await.remove(id);
        Ok(())
    }

    /// The transaction owns the move. Only forget the cached personal fact
    /// once the knowledge row is durable. Conversation exchanges never move.
    pub async fn move_to_knowledge(&self, id: &str) -> Result<bool, StoreError> {
        self.load().await?;
        let mut known = self.known.lock().await;
        if known.get(id).is_none_or(|item| item.place.is_some()) {
            return Ok(false);
        }
        let moved = self.store.move_to_knowledge(id, "memory").await?;
        if moved {
            known.remove(id);
            // Moving a Dream merge may have made its protected originals visible.
            drop(known);
            self.refresh().await?;
        }
        Ok(moved)
    }

    /// Starts over from the database, after something changed there.
    pub async fn refresh(&self) -> Result<(), StoreError> {
        self.load().await?;
        {
            // Held while reading, so nothing saved meanwhile is lost.
            let mut known = self.known.lock().await;
            let stored = self.store.memories().await?;
            *known = stored
                .into_iter()
                .map(|memory| (memory.id.clone(), memory))
                .collect();
        }
        self.more.notify_one();
        Ok(())
    }

    /// The database already dropped them together with the conversation.
    pub async fn conversation_deleted(&self, conversation_id: &str) {
        self.known.lock().await.retain(|_, memory| {
            memory
                .place
                .as_ref()
                .is_none_or(|(conversation, _)| conversation != conversation_id)
        });
    }

    /// What Loki was asked to keep, newest first, and how many exchanges it knows.
    pub async fn list(&self) -> Result<(Vec<Memory>, usize), StoreError> {
        self.load().await?;
        let known = self.known.lock().await;
        let mut facts: Vec<_> = known
            .values()
            .filter(|memory| memory.place.is_none())
            .map(|memory| Memory {
                id: memory.id.clone(),
                text: memory.text.clone(),
                created_at: memory.created_at,
            })
            .collect();
        facts.sort_by(|a, b| (b.created_at, &b.id).cmp(&(a.created_at, &a.id)));
        let exchanges = known
            .values()
            .filter(|memory| self.included(memory))
            .count()
            - facts.len();
        Ok((facts, exchanges))
    }

    /// Best match first.
    pub async fn recall(&self, query: &str) -> Result<Vec<Recalled>, MemoryError> {
        self.load().await?;
        if !self
            .known
            .lock()
            .await
            .values()
            .any(|memory| self.included(memory))
        {
            return Ok(Vec::new());
        }
        let texts = [query.to_owned()];
        let vectors = self.embed(&texts, Purpose::Query, SEARCH_TIMEOUT).await?;
        let query = &vectors[0];
        let embedder = self.embedder.id();
        let threshold = self.embedder.min_score();

        let known = self.known.lock().await;
        let mut found: Vec<_> = known
            .values()
            .filter(|memory| memory.embedder == embedder && self.included(memory))
            .map(|memory| (similarity(query, &memory.vector), memory))
            .filter(|(score, _)| *score >= threshold)
            .collect();
        found.sort_by(|(a, one), (b, other)| {
            b.total_cmp(a)
                .then_with(|| other.created_at.cmp(&one.created_at))
        });
        let mut kept: Vec<(f32, &StoredMemory)> = Vec::new();
        for (score, memory) in found {
            let is_repeat = kept
                .iter()
                .any(|(_, other)| similarity(&other.vector, &memory.vector) > SAME_SCORE);
            if !is_repeat {
                kept.push((score, memory));
            }
            if kept.len() == self.limit {
                break;
            }
        }
        Ok(kept
            .into_iter()
            .map(|(score, memory)| recalled(memory, score))
            .collect())
    }

    /// What to have in mind for a message, facts before exchanges: an earlier
    /// "I do not know" must not come before the answer.
    pub async fn bring_up(&self, message: &str) -> Result<Vec<Recalled>, MemoryError> {
        let matches = self.recall(message).await;
        let known = self.known.lock().await;
        let mut facts: Vec<_> = known
            .values()
            .filter(|memory| memory.place.is_none())
            .collect();
        if facts.len() > ALWAYS_KNOWN {
            facts.clear();
        }
        // Facts need no search, so they are there even when searching fails.
        let mut found = match matches {
            Err(problem) if facts.is_empty() => return Err(problem),
            Err(problem) => {
                tracing::warn!(%problem, "only the facts are remembered");
                Vec::new()
            }
            Ok(found) => found,
        };
        facts.retain(|memory| found.iter().all(|other| other.id != memory.id));
        facts.sort_by(|a, b| (b.created_at, &b.id).cmp(&(a.created_at, &a.id)));
        found.extend(facts.into_iter().map(|memory| recalled(memory, 0.0)));
        // Stable, so each kind keeps its best match first.
        found.sort_by_key(|memory| memory.place.is_some());
        Ok(found)
    }

    /// A finished exchange is waiting to be remembered.
    pub fn exchange_finished(&self) {
        self.more.notify_one();
    }

    /// Embeds in the background until cancelled, so replies never wait for it.
    /// Also catches up on what an earlier version or another embedder left.
    pub async fn keep_up(&self, stop: CancellationToken) {
        loop {
            let caught_up = tokio::select! {
                () = stop.cancelled() => return,
                result = self.catch_up() => result,
            };
            let pause = match caught_up {
                Ok(()) => None,
                Err(MemoryError::Busy) => Some(RETRY_AFTER),
                Err(error) => {
                    tracing::warn!(%error, "memories are waiting to be embedded");
                    Some(RETRY_AFTER)
                }
            };
            tokio::select! {
                () = stop.cancelled() => return,
                () = self.more.notified(), if pause.is_none() => {}
                () = tokio::time::sleep(pause.unwrap_or_default()), if pause.is_some() => {}
            }
        }
    }

    async fn index_batch(&self, texts: &[String]) -> Result<Vec<Vec<f32>>, MemoryError> {
        if !self.background_ready().await {
            return Err(MemoryError::Busy);
        }
        Ok(self.embed(texts, Purpose::Document, EMBED_TIMEOUT).await?)
    }

    pub async fn catch_up(&self) -> Result<(), MemoryError> {
        self.load().await?;
        let embedder = self.embedder.id();
        loop {
            let mut turns = self
                .store
                .unremembered(BATCH as u32, self.remember_remarks())
                .await?;
            if !self.remember_remarks() {
                turns.retain(|turn| !turn.conversation_id.starts_with("remarks-"));
            }
            if turns.is_empty() {
                break;
            }
            let texts: Vec<_> = turns.iter().map(retell).collect();
            let vectors = self.index_batch(&texts).await?;
            for ((turn, text), values) in turns.iter().zip(&texts).zip(&vectors) {
                // Held while saving, so deleting the conversation comes before or after.
                let mut known = self.known.lock().await;
                // The switch may have changed while the embedder was busy.
                if turn.conversation_id.starts_with("remarks-") && !self.remember_remarks() {
                    continue;
                }
                let new = NewMemory {
                    text,
                    turn_id: Some(&turn.id),
                    vector: Some(Vector {
                        embedder: &embedder,
                        values,
                    }),
                };
                if let Some(saved) = self.store.add_memory(&new).await? {
                    known.insert(saved.id.clone(), saved);
                }
            }
        }
        loop {
            let stale: Vec<(String, String)> = self
                .known
                .lock()
                .await
                .values()
                .filter(|memory| memory.embedder != embedder && self.included(memory))
                .take(BATCH)
                .map(|memory| (memory.id.clone(), memory.text.clone()))
                .collect();
            if stale.is_empty() {
                return Ok(());
            }
            let (ids, texts): (Vec<_>, Vec<_>) = stale.into_iter().unzip();
            let vectors = self.index_batch(&texts).await?;
            for (id, values) in ids.into_iter().zip(vectors) {
                let vector = Vector {
                    embedder: &embedder,
                    values: &values,
                };
                let mut known = self.known.lock().await;
                if let Some(memory) = known.get_mut(&id)
                    && self.included(memory)
                {
                    self.store.set_vector(&id, vector).await?;
                    memory.embedder.clone_from(&embedder);
                    memory.vector = values;
                }
            }
        }
    }
}
