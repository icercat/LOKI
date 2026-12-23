//! Runs turns. One conversation handles one turn at a time, in order; the
//! database is the queue, so queued turns are never held only in memory.

mod run;

use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

use loki_protocol::{
    Conversation, ErrorKind, Stage, StepDetail, TraceStep, TurnError, TurnStatus, TurnView,
};
use thiserror::Error;
use tokio::sync::broadcast;
use tokio_util::sync::CancellationToken;

use crate::{
    slots::{ContextBuilder, ModelProvider},
    store::{Accepted, NewTurn, Outcome, Store, StoreError, stage_of},
};

const EVENT_BUFFER: usize = 4096;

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
}

#[derive(Debug, Error)]
pub enum EngineError {
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error("the message is empty")]
    EmptyMessage,
}

pub struct EngineSettings {
    pub system_prompt: String,
}

#[derive(Default)]
struct Active {
    /// Set once by `shut_down`; nothing new is claimed after it.
    stopping: bool,
    /// Conversations that currently have a worker.
    working: HashSet<String>,
    running: HashMap<String, Running>,
}

struct Running {
    conversation_id: String,
    cancel: CancellationToken,
    reply: String,
}

struct Shared {
    store: Arc<Store>,
    model: Arc<dyn ModelProvider>,
    context: Arc<dyn ContextBuilder>,
    settings: EngineSettings,
    events: broadcast::Sender<Event>,
    active: Mutex<Active>,
}

#[derive(Clone)]
pub struct Engine {
    shared: Arc<Shared>,
}

impl Engine {
    /// Must be created inside a Tokio runtime.
    pub fn new(
        store: Arc<Store>,
        model: Arc<dyn ModelProvider>,
        context: Arc<dyn ContextBuilder>,
        settings: EngineSettings,
    ) -> Self {
        let (events, _) = broadcast::channel(EVENT_BUFFER);
        Self {
            shared: Arc::new(Shared {
                store,
                model,
                context,
                settings,
                events,
                active: Mutex::default(),
            }),
        }
    }

    pub fn store(&self) -> &Store {
        &self.shared.store
    }

    pub fn model(&self) -> &Arc<dyn ModelProvider> {
        &self.shared.model
    }

    pub fn subscribe(&self) -> broadcast::Receiver<Event> {
        self.shared.events.subscribe()
    }

    pub fn create_conversation(&self) -> Result<Conversation, EngineError> {
        let conversation = self.shared.store.create_conversation()?;
        self.emit(Event::ConversationChanged(conversation.clone()));
        Ok(conversation)
    }

    pub fn delete_conversation(&self, id: &str) -> Result<(), EngineError> {
        for running in self.active().running.values() {
            if running.conversation_id == id {
                running.cancel.cancel();
            }
        }
        self.shared.store.delete_conversation(id)?;
        self.emit(Event::ConversationRemoved(id.to_owned()));
        Ok(())
    }

    pub fn start_turn(&self, new: &NewTurn<'_>) -> Result<TurnView, EngineError> {
        if new.text.trim().is_empty() {
            return Err(EngineError::EmptyMessage);
        }
        self.accepted(self.shared.store.accept_turn(new)?)
    }

    pub fn retry_turn(
        &self,
        turn_id: &str,
        retry_of: &str,
        device: &str,
    ) -> Result<TurnView, EngineError> {
        self.accepted(self.shared.store.accept_retry(turn_id, retry_of, device)?)
    }

    fn accepted(&self, accepted: Accepted) -> Result<TurnView, EngineError> {
        let Accepted { turn, is_new } = accepted;
        if is_new {
            let conversation = self.shared.store.conversation(&turn.conversation_id)?;
            self.emit(Event::ConversationChanged(conversation));
            self.emit(Event::TurnStatus(turn.clone()));
            for step in self.shared.store.trace(&turn.id)? {
                self.emit_step(&turn, step);
            }
            self.wake(&turn.conversation_id);
        }
        Ok(turn)
    }

    /// Stopping a finished turn does nothing.
    pub fn cancel_turn(&self, turn_id: &str) -> Result<(), EngineError> {
        let active = self.active();
        if let Some(running) = active.running.get(turn_id) {
            running.cancel.cancel();
            return Ok(());
        }
        // Workers claim turns while holding `active`, so this one cannot start now.
        let turn = self.shared.store.turn(turn_id)?;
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
            let (turn, step) = self.shared.store.finish_turn(turn_id, &outcome, step)?;
            self.emit_step(&turn, step);
            self.emit(Event::TurnStatus(turn));
        }
        Ok(())
    }

    /// Turns of a conversation, including text that is still streaming.
    pub fn snapshot(&self, id: &str) -> Result<(Conversation, Vec<TurnView>), EngineError> {
        let active = self.active();
        let conversation = self.shared.store.conversation(id)?;
        let turns = self.shared.store.turns(id)?;
        let turns = turns
            .into_iter()
            .map(|turn| match active.running.get(&turn.id) {
                Some(running) => TurnView {
                    reply_text: running.reply.clone(),
                    ..turn
                },
                None => turn,
            })
            .collect();
        Ok((conversation, turns))
    }

    /// Stops running turns so their partial replies are saved. Queued turns
    /// stay queued; the next host reports them as interrupted.
    pub async fn shut_down(&self) {
        {
            let mut active = self.active();
            active.stopping = true;
            for running in active.running.values() {
                running.cancel.cancel();
            }
        }
        for _ in 0..40 {
            if self.active().working.is_empty() {
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
    }

    fn wake(&self, conversation_id: &str) {
        let mut active = self.active();
        if !active.stopping && active.working.insert(conversation_id.to_owned()) {
            let engine = self.clone();
            let conversation_id = conversation_id.to_owned();
            tokio::spawn(async move { engine.work(&conversation_id).await });
        }
    }

    async fn work(&self, conversation_id: &str) {
        while let Some((turn, cancel)) = self.claim(conversation_id) {
            if let Err(error) = self.run(&turn, &cancel).await {
                // Deleting a conversation mid-reply lands here as NotFound.
                tracing::warn!(turn = turn.id, %error, "turn could not be saved");
                self.abandon(&turn, &error);
            }
            self.active().running.remove(&turn.id);
        }
    }

    /// A turn that broke off must still end, or it could be neither stopped nor
    /// retried. Whatever part of the reply was saved stays.
    fn abandon(&self, turn: &TurnView, cause: &EngineError) {
        let error = TurnError {
            kind: ErrorKind::HostFailed,
            stage: self
                .shared
                .store
                .turn(&turn.id)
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
        if let Ok((turn, step)) = self.shared.store.finish_turn(&turn.id, &outcome, step) {
            self.emit_step(&turn, step);
            self.emit(Event::TurnStatus(turn));
        }
    }

    /// Takes the next queued turn, or retires this conversation's worker.
    fn claim(&self, conversation_id: &str) -> Option<(TurnView, CancellationToken)> {
        let mut active = self.active();
        if active.stopping {
            active.working.remove(conversation_id);
            return None;
        }
        let next = self
            .shared
            .store
            .next_queued(conversation_id)
            .and_then(|next| {
                if let Some(turn) = &next {
                    self.shared
                        .store
                        .set_status(&turn.id, TurnStatus::BuildingContext)?;
                }
                Ok(next)
            })
            .unwrap_or_else(|error| {
                tracing::error!(%error, "could not read the queue");
                None
            });
        let Some(turn) = next else {
            active.working.remove(conversation_id);
            return None;
        };
        let cancel = CancellationToken::new();
        active.running.insert(
            turn.id.clone(),
            Running {
                conversation_id: conversation_id.to_owned(),
                cancel: cancel.clone(),
                reply: String::new(),
            },
        );
        Some((turn, cancel))
    }

    /// Never hold the guard across an await.
    fn active(&self) -> MutexGuard<'_, Active> {
        self.shared
            .active
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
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
