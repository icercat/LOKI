//! Runs turns. One conversation handles one turn at a time, in order; the
//! database is the queue, so queued turns are never held only in memory.

mod omni;
mod permit;
mod record;
mod run;
mod sleep;
mod tools;
mod work;

use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, RwLock, atomic::AtomicBool},
    time::Duration,
};

use loki_protocol::{
    Conversation, DreamReport, ErrorKind, Stage, StepDetail, TraceStep, TurnError, TurnStatus,
    TurnView,
};
use thiserror::Error;
use tokio::{
    sync::{Mutex, MutexGuard, broadcast},
    time::Instant,
};
use tokio_util::sync::CancellationToken;

use crate::{
    Memories,
    slots::{ContextBuilder, ModelProvider, Reviewer, Tool},
    store::{Accepted, NewTurn, Outcome, Store, StoreError, stage_of},
};

pub use permit::{Reply, Trusts};
use permit::{Trusted, Waiting};
pub use sleep::{DreamError, Dreamer};
use tools::ChatPrompt;
use work::Work;

const EVENT_BUFFER: usize = 4096;
/// How long a worker outlasts a database that stopped answering.
const QUEUE_RETRIES: u32 = 60;
const QUEUE_RETRY_AFTER: Duration = Duration::from_millis(500);

#[derive(Debug, Clone)]
pub enum Event {
    ConversationChanged(Conversation),
    ConversationRemoved(String),
    TurnStatus(TurnView),
    Delta {
        turn_id: String,
        conversation_id: String,
        /// UTF-16 units already sent before this piece.
        offset: u32,
        text: String,
    },
    Step {
        conversation_id: String,
        step: TraceStep,
    },
    /// What may go on without asking for how much longer.
    TrustChanged {
        conversation_id: String,
        left: Trusts,
    },
    /// `None` when one that was asked for came to nothing.
    Dreamt(Option<DreamReport>),
    /// The model wants the avatar to do something.
    AvatarPlay(String),
}

/// Where a message was written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    /// In the host's own app.
    Host,
    /// On another device.
    Device,
}

/// A conversation as it is right now.
#[derive(Debug, Clone)]
pub struct Snapshot {
    pub conversation: Conversation,
    pub turns: Vec<TurnView>,
    pub trusted: Trusts,
}

#[derive(Debug, Error)]
pub enum EngineError {
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error("the message is empty")]
    EmptyMessage,
    #[error("請先啟動並選用本機 Qwen2.5-Omni-3B 服務。")]
    OmniUnavailable,
    #[error("Omni 正在處理其他訊息，請稍後再試。")]
    OmniBusy,
    #[error("主機正在關閉，請稍後再試。")]
    Stopping,
}

pub struct EngineSettings {
    /// Initial base prompt, replaceable with [`Engine::set_base_prompt`].
    pub system_prompt: String,
    /// Tells the model about the components an app can draw in a reply.
    pub components: bool,
}

/// The replaceable parts an engine works with.
pub struct Parts {
    pub store: Arc<dyn Store>,
    pub model: Arc<dyn ModelProvider>,
    pub context: Arc<dyn ContextBuilder>,
    pub tools: Vec<Arc<dyn Tool>>,
    pub memories: Option<Arc<Memories>>,
    /// Without one the user is asked about every command.
    pub guard: Option<Guard>,
    /// Without one nothing is gone through while nobody talks.
    pub dreamer: Option<Dreamer>,
}

/// Whoever holds the second lock.
pub struct Guard {
    pub reviewer: Arc<dyn Reviewer>,
    /// Passed the exam. Only then may a yes last for a while.
    pub is_proven: bool,
}

struct Active {
    /// Shutdown or an update reservation prevents new workers and dreams.
    stopping: bool,
    /// A normal shutdown may persist late turns for the next host. An
    /// automatic update promises an empty queue until the process exits.
    update_reserved: bool,
    /// Conversations that currently have a worker.
    working: HashSet<String>,
    /// A retired worker could not establish that its queue was empty.
    unchecked_queues: HashSet<String>,
    running: HashMap<String, Running>,
    omni: omni::OmniTurns,
    trusted: Trusted,
    /// What a turn found out, for the next one of its conversation to go on with.
    handed_over: HashMap<String, (String, Work)>,
    /// Turns the host's own app started. Only these profit from a lasting yes.
    at_host: HashSet<String>,
    /// When somebody last talked or was answered.
    stirred: Instant,
    /// Includes background work without changing when dreams are scheduled.
    last_finished: Instant,
    /// Ends the dream that is going on.
    dreaming: Option<CancellationToken>,
}

impl Default for Active {
    fn default() -> Self {
        let now = Instant::now();
        Self {
            stopping: false,
            update_reserved: false,
            working: HashSet::new(),
            unchecked_queues: HashSet::new(),
            running: HashMap::new(),
            omni: omni::OmniTurns::default(),
            trusted: Trusted::default(),
            handed_over: HashMap::new(),
            at_host: HashSet::new(),
            stirred: now,
            last_finished: now,
            dreaming: None,
        }
    }
}

impl Active {
    fn retire(&mut self, conversation_id: &str, drained: bool) {
        self.working.remove(conversation_id);
        if drained {
            self.unchecked_queues.remove(conversation_id);
        } else {
            self.unchecked_queues.insert(conversation_id.to_owned());
        }
        self.last_finished = Instant::now();
    }

    fn end_dream(&mut self) {
        self.dreaming = None;
        self.last_finished = Instant::now();
    }

    fn idle_for(&self, quiet_for: Duration) -> bool {
        !self.stopping
            && self.working.is_empty()
            && self.unchecked_queues.is_empty()
            && self.running.is_empty()
            && self.dreaming.is_none()
            && self.stirred.max(self.last_finished).elapsed() >= quiet_for
    }
}

struct Running {
    conversation_id: String,
    cancel: CancellationToken,
    reply: String,
    /// The tool request the user has not answered yet.
    waiting: Option<Waiting>,
}

struct Shared {
    parts: Parts,
    prompt: ChatPrompt,
    extra_tools: RwLock<Vec<Arc<dyn Tool>>>,
    events: broadcast::Sender<Event>,
    active: Mutex<Active>,
    omni_generation: tokio::sync::Semaphore,
    /// Set once the model has refused tools, until the host restarts.
    model_refuses_tools: AtomicBool,
    stop: CancellationToken,
}

#[derive(Clone)]
pub struct Engine {
    shared: Arc<Shared>,
}

impl Engine {
    /// Must be created inside a Tokio runtime.
    pub fn new(parts: Parts, settings: EngineSettings) -> Self {
        let (events, _) = broadcast::channel(EVENT_BUFFER);
        let stop = CancellationToken::new();
        if let Some(memories) = parts.memories.clone() {
            let stop = stop.clone();
            tokio::spawn(async move { memories.keep_up(stop).await });
        }
        let engine = Self {
            shared: Arc::new(Shared {
                parts,
                prompt: ChatPrompt::new(settings),
                extra_tools: RwLock::default(),
                events,
                active: Mutex::default(),
                omni_generation: tokio::sync::Semaphore::new(1),
                model_refuses_tools: AtomicBool::new(false),
                stop,
            }),
        };
        tokio::spawn(engine.clone().rest());
        engine
    }

    /// Replaces the base prompt for all clones. Turns already running keep their snapshot.
    pub fn set_base_prompt(&self, text: String) {
        self.shared.prompt.set_base(text);
    }

    /// The current base text without any guidance added for a particular turn.
    pub fn base_prompt(&self) -> String {
        self.shared.prompt.snapshot().to_string()
    }

    pub fn store(&self) -> &dyn Store {
        &*self.shared.parts.store
    }

    pub fn model(&self) -> &Arc<dyn ModelProvider> {
        &self.shared.parts.model
    }

    pub fn memories(&self) -> Option<&Arc<Memories>> {
        self.shared.parts.memories.as_ref()
    }

    pub fn subscribe(&self) -> broadcast::Receiver<Event> {
        self.shared.events.subscribe()
    }

    /// Workers cover queued turns, streaming, tools and pending approvals, even
    /// after the caller disconnects. A busy lock may mean a turn is being saved.
    pub fn is_idle_for(&self, quiet_for: Duration) -> bool {
        self.idle(quiet_for).is_some()
    }

    /// Called with host request admission locked. A dream must claim this
    /// same lock, so it either prevents reservation or sees `stopping`.
    pub fn reserve_update(&self, quiet_for: Duration) -> bool {
        let Some(mut active) = self.idle(quiet_for) else {
            return false;
        };
        active.stopping = true;
        active.update_reserved = true;
        true
    }

    fn idle(&self, quiet_for: Duration) -> Option<MutexGuard<'_, Active>> {
        let active = self.shared.active.try_lock().ok()?;
        (!self.shared.stop.is_cancelled() && active.idle_for(quiet_for)).then_some(active)
    }

    /// Only the updater must reject a turn after reserving an idle host.
    async fn accepting(&self) -> Result<MutexGuard<'_, Active>, EngineError> {
        let active = self.active().await;
        if active.update_reserved {
            return Err(EngineError::Stopping);
        }
        Ok(active)
    }

    pub async fn create_conversation(&self) -> Result<Conversation, EngineError> {
        let conversation = self.shared.parts.store.create_conversation().await?;
        self.emit(Event::ConversationChanged(conversation.clone()));
        Ok(conversation)
    }

    /// Speech that has already happened should not start a second model call.
    pub async fn append_remark(
        &self,
        id: &str,
        device: &str,
        text: &str,
    ) -> Result<TurnView, EngineError> {
        let _guard = self.accepting().await?;
        let store = &self.shared.parts.store;
        let accepted = store.append_remark(id, device, text).await?;
        let turn = accepted.turn;
        if accepted.is_new {
            self.emit(Event::ConversationChanged(
                store.conversation(&turn.conversation_id).await?,
            ));
            self.emit(Event::TurnStatus(turn.clone()));
            if let Some(memories) = self.memories()
                && memories.remember_remarks()
            {
                memories.exchange_finished();
            }
        }
        Ok(turn)
    }

    pub async fn delete_conversation(&self, id: &str) -> Result<(), EngineError> {
        {
            let mut active = self.active().await;
            for running in active.running.values() {
                if running.conversation_id == id {
                    running.cancel.cancel();
                }
            }
            active.trusted.end(id);
            active.handed_over.remove(id);
            active.wake_up();
            // Serialize deletion with acceptance and claim. A failed deletion
            // must not turn queued Omni requests into ordinary text turns.
            self.shared.parts.store.delete_conversation(id).await?;
            active.omni.delete_conversation(id);
            active.unchecked_queues.remove(id);
        }
        if let Some(memories) = self.memories() {
            memories.conversation_deleted(id).await;
        }
        self.emit(Event::ConversationRemoved(id.to_owned()));
        Ok(())
    }

    pub async fn start_turn(
        &self,
        new: &NewTurn<'_>,
        origin: Origin,
    ) -> Result<TurnView, EngineError> {
        if new.text.trim().is_empty() {
            return Err(EngineError::EmptyMessage);
        }
        let mut active = self.accepting().await?;
        active.wake_up();
        let accepted = self.shared.parts.store.accept_turn(new).await?;
        self.announce(&mut active, accepted, origin).await
    }

    pub async fn retry_turn(
        &self,
        turn_id: &str,
        retry_of: &str,
        device: &str,
        origin: Origin,
    ) -> Result<TurnView, EngineError> {
        let mut active = self.accepting().await?;
        active.wake_up();
        let accepted = self
            .shared
            .parts
            .store
            .accept_retry(turn_id, retry_of, device)
            .await?;
        // The work that was handed to the first try is for this one now.
        if let Some((meant_for, _)) = active.handed_over.get_mut(&accepted.turn.conversation_id)
            && meant_for == retry_of
        {
            *meant_for = accepted.turn.id.clone();
        }
        self.announce(&mut active, accepted, origin).await
    }

    /// Workers claim turns while holding `active`, so holding it since before
    /// the turn was saved means nobody hears it started before it was queued.
    async fn announce(
        &self,
        active: &mut Active,
        accepted: Accepted,
        origin: Origin,
    ) -> Result<TurnView, EngineError> {
        let Accepted { turn, is_new } = accepted;
        if is_new {
            if origin == Origin::Host {
                active.at_host.insert(turn.id.clone());
            }
            // Saved, so it must run even if the database fails from here on.
            self.wake(active, &turn.conversation_id);
            let conversation = self
                .shared
                .parts
                .store
                .conversation(&turn.conversation_id)
                .await?;
            self.emit(Event::ConversationChanged(conversation));
            self.emit(Event::TurnStatus(turn.clone()));
            for step in self.shared.parts.store.trace(&turn.id).await? {
                self.emit_step(&turn, step);
            }
        }
        Ok(turn)
    }

    /// Stopping a finished turn does nothing.
    pub async fn cancel_turn(&self, turn_id: &str) -> Result<(), EngineError> {
        let mut active = self.active().await;
        if let Some(running) = active.running.get(turn_id) {
            running.cancel.cancel();
            active.omni.discard(turn_id);
            return Ok(());
        }
        active.at_host.remove(turn_id);
        // Workers claim turns while holding `active`, so this one cannot start now.
        let turn = self.shared.parts.store.turn(turn_id).await?;
        // Queued, or left behind when its result could not be saved.
        if !turn.status.is_terminal() {
            let outcome = Outcome {
                status: TurnStatus::Cancelled,
                reply: "",
                error: None,
                usage: None,
            };
            let step = StepDetail::Cancelled {
                stage: stage_of(turn.status),
                reasoning: String::new(),
            };
            let (turn, step) = self
                .shared
                .parts
                .store
                .finish_turn(turn_id, &outcome, step)
                .await?;
            active.omni.discard(turn_id);
            self.emit_step(&turn, step);
            self.emit(Event::TurnStatus(turn));
        }
        Ok(())
    }

    /// Turns of a conversation, including text that is still streaming.
    pub async fn snapshot(&self, id: &str) -> Result<Snapshot, EngineError> {
        let mut active = self.active().await;
        let conversation = self.shared.parts.store.conversation(id).await?;
        let turns = self.shared.parts.store.turns(id).await?;
        let turns = turns
            .into_iter()
            .map(|turn| match active.running.get(&turn.id) {
                Some(running) => TurnView {
                    reply_text: running.reply.clone(),
                    pending: running.waiting.as_ref().map(|it| it.question.clone()),
                    ..turn
                },
                None => turn,
            })
            .collect();
        Ok(Snapshot {
            conversation,
            turns,
            trusted: active.trusted.left(id),
        })
    }

    /// Stops running turns so their partial replies are saved. Queued turns
    /// stay queued; the next host reports them as interrupted.
    pub async fn shut_down(&self) {
        self.shared.stop.cancel();
        {
            let mut active = self.active().await;
            active.stopping = true;
            active.omni = omni::OmniTurns::default();
            for running in active.running.values() {
                running.cancel.cancel();
            }
        }
        for _ in 0..40 {
            if self.active().await.working.is_empty() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    fn wake(&self, active: &mut Active, conversation_id: &str) {
        if !active.stopping && active.working.insert(conversation_id.to_owned()) {
            let engine = self.clone();
            let conversation_id = conversation_id.to_owned();
            tokio::spawn(async move { engine.work(&conversation_id).await });
        }
    }

    async fn work(&self, conversation_id: &str) {
        while let Some((turn, cancel)) = self.claim(conversation_id).await {
            if let Err(error) = self.run(&turn, &cancel).await {
                // Deleting a conversation mid-reply lands here as NotFound.
                tracing::warn!(turn = turn.id, %error, "turn could not be saved");
                self.abandon(&turn, &error).await;
            }
            let mut active = self.active().await;
            active.running.remove(&turn.id);
            active.omni.discard(&turn.id);
            active.at_host.remove(&turn.id);
            active.stirred = Instant::now();
        }
    }

    /// A turn that broke off must still end, or it could be neither stopped nor
    /// retried. Whatever part of the reply was saved stays.
    async fn abandon(&self, turn: &TurnView, cause: &EngineError) {
        let error = TurnError {
            kind: ErrorKind::HostFailed,
            stage: self
                .shared
                .parts
                .store
                .turn(&turn.id)
                .await
                .map_or(Stage::Queue, |turn| stage_of(turn.status)),
            detail: cause.to_string(),
        };
        let outcome = Outcome {
            status: TurnStatus::Failed,
            reply: "",
            error: Some(&error),
            usage: None,
        };
        let step = StepDetail::Failed {
            error: error.clone(),
            response: None,
            reasoning: String::new(),
        };
        let saved = self
            .shared
            .parts
            .store
            .finish_turn(&turn.id, &outcome, step)
            .await;
        if let Ok((turn, step)) = saved {
            self.emit_step(&turn, step);
            self.emit(Event::TurnStatus(turn));
        }
    }

    /// Takes the next queued turn, or retires this conversation's worker. Waits
    /// out a database that is briefly away, so queued messages are not stranded.
    async fn claim(&self, conversation_id: &str) -> Option<(TurnView, CancellationToken)> {
        let mut failures = 0;
        loop {
            let mut active = self.active().await;
            if active.stopping {
                active.working.remove(conversation_id);
                return None;
            }
            match self.take_next(conversation_id).await {
                Ok(Some(turn)) => {
                    let cancel = CancellationToken::new();
                    active.running.insert(
                        turn.id.clone(),
                        Running {
                            conversation_id: conversation_id.to_owned(),
                            cancel: cancel.clone(),
                            reply: String::new(),
                            waiting: None,
                        },
                    );
                    return Some((turn, cancel));
                }
                Err(error) if failures < QUEUE_RETRIES => {
                    if failures == 0 {
                        tracing::warn!(%error, "could not read the queue, trying again");
                    }
                    failures += 1;
                }
                ended => {
                    active.retire(conversation_id, ended.is_ok());
                    if let Err(error) = ended {
                        tracing::error!(%error, "gave up reading the queue");
                    }
                    return None;
                }
            }
            drop(active);
            tokio::time::sleep(QUEUE_RETRY_AFTER).await;
        }
    }

    async fn take_next(&self, conversation_id: &str) -> Result<Option<TurnView>, StoreError> {
        let store = &self.shared.parts.store;
        let next = store.next_queued(conversation_id).await?;
        if let Some(turn) = &next {
            store
                .set_status(&turn.id, TurnStatus::BuildingContext)
                .await?;
        }
        Ok(next)
    }

    /// Held across database calls that must not interleave with a claim, never
    /// across a model call.
    async fn active(&self) -> MutexGuard<'_, Active> {
        self.shared.active.lock().await
    }

    /// No receivers is normal: nobody has the app open.
    fn emit(&self, event: Event) {
        let _ = self.shared.events.send(event);
    }

    fn emit_step(&self, turn: &TurnView, step: TraceStep) {
        self.emit(Event::Step {
            conversation_id: turn.conversation_id.clone(),
            step,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn idle_requires_a_drained_queue_and_a_full_quiet_interval() {
        let quiet = Duration::from_secs(10);
        let before = Instant::now() - quiet;
        let mut active = Active {
            stirred: before,
            last_finished: before,
            ..Active::default()
        };
        assert!(active.idle_for(quiet));
        active.working.insert("chat".into());
        assert!(!active.idle_for(Duration::ZERO));
        active.retire("chat", false);
        assert!(!active.idle_for(Duration::ZERO));
        active.working.insert("chat".into());
        active.retire("chat", true);
        assert!(active.idle_for(Duration::ZERO));
        assert!(!active.idle_for(quiet));

        active.last_finished = before;
        active.wake_up();
        assert!(!active.idle_for(quiet));
        active.stopping = true;
        assert!(!active.idle_for(Duration::ZERO));
    }

    #[test]
    fn an_interrupted_dream_restarts_quiet_time_when_it_ends() {
        let quiet = Duration::from_secs(10);
        let before = Instant::now() - quiet;
        let mut active = Active {
            stirred: before,
            last_finished: before,
            ..Active::default()
        };
        let stop = CancellationToken::new();
        let woken = active.begin_dream(&stop).unwrap();
        woken.cancel();
        assert!(!active.idle_for(Duration::ZERO));
        active.end_dream();
        assert_eq!(active.stirred, before);
        assert!(active.idle_for(Duration::ZERO));
        assert!(!active.idle_for(quiet));

        // The scheduler may have already finished its preliminary idle check.
        active.stopping = true;
        assert!(matches!(active.begin_dream(&stop), Err(DreamError::Busy)));
        assert!(active.dreaming.is_none());
    }
}
