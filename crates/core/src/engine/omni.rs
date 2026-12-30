//! Ephemeral inputs and playback rights. The store only ever sees NewTurn.

use std::collections::{HashMap, VecDeque};

use loki_protocol::{TurnStatus, TurnView};

use super::{Engine, EngineError, NewTurn, Origin, StoreError};
use crate::slots::OmniInput;

const MAX_PENDING: usize = 4;
const MAX_PLAYBACK: usize = 64;

struct Owner {
    conversation_id: String,
    // None identifies the authenticated host. Display names are not unique.
    device_id: Option<String>,
}

#[derive(Default)]
pub(super) struct OmniTurns {
    pending: HashMap<String, (Owner, OmniInput)>,
    playback: VecDeque<(String, Owner)>,
}

impl OmniTurns {
    pub(super) fn delete_conversation(&mut self, id: &str) {
        self.pending
            .retain(|_, (owner, _)| owner.conversation_id != id);
        self.playback
            .retain(|(_, owner)| owner.conversation_id != id);
    }

    pub(super) fn discard(&mut self, id: &str) {
        self.pending.remove(id);
    }

    /// Tool continuations can request speech for the final answer, but cannot
    /// replay the original recording or image.
    pub(super) fn take_input(&mut self, id: &str) -> Option<OmniInput> {
        let (_, input) = self.pending.get_mut(id)?;
        Some(OmniInput {
            audio: input.audio.take(),
            image: input.image.take(),
            speak: input.speak,
        })
    }

    pub(super) fn completed(&mut self, turn: &TurnView) {
        if let Some((owner, input)) = self.pending.remove(&turn.id)
            && input.speak
            && !turn.reply_text.trim().is_empty()
        {
            if self.playback.len() == MAX_PLAYBACK {
                self.playback.pop_front();
            }
            self.playback.push_back((turn.id.clone(), owner));
        }
    }
}

impl Engine {
    pub async fn start_omni_turn(
        &self,
        new: &NewTurn<'_>,
        device_id: Option<&str>,
        input: OmniInput,
    ) -> Result<TurnView, EngineError> {
        if new.text.trim().is_empty() {
            return Err(EngineError::EmptyMessage);
        }
        if !self.model().supports_omni() {
            return Err(EngineError::OmniUnavailable);
        }
        let mut active = self.accepting().await?;
        if active.stopping {
            return Err(EngineError::Stopping);
        }
        if active.omni.pending.len() >= MAX_PENDING {
            // A duplicate remains idempotent even while the queue is full.
            return match self.store().turn(new.turn_id).await {
                Ok(turn) => Ok(turn),
                Err(StoreError::NotFound) => Err(EngineError::OmniBusy),
                Err(error) => Err(error.into()),
            };
        }
        active.wake_up();
        let accepted = self.store().accept_turn(new).await?;
        if accepted.is_new {
            let owner = Owner {
                conversation_id: accepted.turn.conversation_id.clone(),
                device_id: device_id.map(str::to_owned),
            };
            active
                .omni
                .pending
                .insert(accepted.turn.id.clone(), (owner, input));
        }
        let origin = if device_id.is_some() {
            Origin::Device
        } else {
            Origin::Host
        };
        self.announce(&mut active, accepted, origin).await
    }

    pub async fn can_play_omni(&self, id: &str, device_id: Option<&str>) -> bool {
        if let Some(device) = device_id
            && !matches!(self.store().device_is_active(device).await, Ok(true))
        {
            return false;
        }
        let active = self.active().await;
        let Some((_, owner)) = active.omni.playback.iter().find(|(key, _)| key == id) else {
            return false;
        };
        owner.device_id.as_deref() == device_id
            && self.store().turn(id).await.is_ok_and(|turn| {
                turn.status == TurnStatus::Completed
                    && turn.conversation_id == owner.conversation_id
            })
    }
}
