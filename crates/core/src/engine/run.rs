//! One turn from claimed to finished.

use std::time::Duration;

use futures::StreamExt;
use loki_protocol::{ErrorKind, Stage, StepDetail, TurnError, TurnStatus, TurnView, Usage};
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use super::{Engine, EngineError, Event};
use crate::{
    slots::{ContextError, ContextInput, FinishReason, ModelError, ModelEvent, ModelRequest},
    store::Outcome,
};

const SAVE_EVERY: Duration = Duration::from_secs(1);
const MAX_RESPONSE_BYTES: usize = 64 * 1024;

#[derive(Default)]
struct Progress {
    reply: String,
    reply_utf16: u32,
    reasoning: String,
}

enum Ending {
    Completed(FinishReason, Option<Usage>),
    Cancelled(Stage),
    Failed(TurnError, Option<String>),
}

impl Ending {
    fn context_failed(error: &ContextError) -> Self {
        let kind = match error {
            ContextError::MessageTooLong { .. } => ErrorKind::MessageTooLong,
            ContextError::Failed { .. } => ErrorKind::ContextFailed,
        };
        Self::Failed(
            TurnError {
                kind,
                stage: Stage::Context,
                detail: error.to_string(),
            },
            None,
        )
    }

    fn model_failed(error: ModelError, stage: Stage) -> Self {
        let kind = match &error {
            ModelError::Unreachable { .. } => ErrorKind::Unreachable,
            ModelError::Unauthorized => ErrorKind::Unauthorized,
            ModelError::RateLimited { .. } => ErrorKind::RateLimited,
            ModelError::TimedOut { .. } => ErrorKind::TimedOut,
            ModelError::Rejected { .. } => ErrorKind::Rejected,
            ModelError::InvalidResponse { .. } => ErrorKind::InvalidResponse,
            ModelError::Interrupted { .. } => ErrorKind::Interrupted,
        };
        let detail = error.to_string();
        let response = match error {
            ModelError::Rejected { body, .. } => Some(truncate(body)),
            _ => None,
        };
        Self::Failed(
            TurnError {
                kind,
                stage,
                detail,
            },
            response,
        )
    }
}

fn truncate(mut body: String) -> String {
    if body.len() > MAX_RESPONSE_BYTES {
        let end = (0..=MAX_RESPONSE_BYTES)
            .rev()
            .find(|&index| body.is_char_boundary(index))
            .unwrap_or(0);
        body.truncate(end);
    }
    body
}

impl Engine {
    pub(super) async fn run(
        &self,
        turn: &TurnView,
        cancel: &CancellationToken,
    ) -> Result<(), EngineError> {
        let mut progress = Progress::default();
        let ending = self.answer(turn, cancel, &mut progress).await?;
        self.finish(turn, &progress, ending).await
    }

    async fn answer(
        &self,
        turn: &TurnView,
        cancel: &CancellationToken,
        progress: &mut Progress,
    ) -> Result<Ending, EngineError> {
        let shared = &self.shared;
        self.emit_status(turn, TurnStatus::BuildingContext);

        let descriptor = shared.model.descriptor();
        let budget_tokens = descriptor
            .context_tokens
            .saturating_sub(descriptor.max_output_tokens);
        let input = ContextInput {
            system_prompt: shared.settings.system_prompt.clone(),
            history: shared
                .store
                .history_before(&turn.conversation_id, turn.position)
                .await?,
            user_message: turn.user_text.clone(),
            budget_tokens,
        };
        let built = tokio::select! {
            biased;
            () = cancel.cancelled() => return Ok(Ending::Cancelled(Stage::Context)),
            built = shared.context.build(input) => match built {
                Ok(built) => built,
                Err(error) => return Ok(Ending::context_failed(&error)),
            },
        };
        self.step(
            turn,
            StepDetail::ContextBuilt {
                included: built.included.len() as u32,
                omitted: built.omitted,
                estimated_tokens: built.estimated_tokens,
                budget_tokens,
            },
        )
        .await?;

        let request = ModelRequest {
            messages: built.messages,
        };
        let wire = shared.model.wire_request(&request);
        self.step(
            turn,
            StepDetail::ModelCalled {
                slot: descriptor.kind,
                model: descriptor.model,
                endpoint: wire.endpoint,
                body: wire.body,
            },
        )
        .await?;
        self.advance(turn, TurnStatus::CallingModel).await?;

        let mut stream = tokio::select! {
            biased;
            () = cancel.cancelled() => return Ok(Ending::Cancelled(Stage::Model)),
            opened = shared.model.stream_chat(request) => match opened {
                Ok(stream) => stream,
                Err(error) => return Ok(Ending::model_failed(error, Stage::Model)),
            },
        };

        let mut stage = Stage::Model;
        let mut saved_at = Instant::now();
        loop {
            let next = tokio::select! {
                biased;
                () = cancel.cancelled() => return Ok(Ending::Cancelled(stage)),
                next = stream.next() => next,
            };
            let event = match next {
                Some(Ok(event)) => event,
                Some(Err(error)) => return Ok(Ending::model_failed(error, stage)),
                None => {
                    let error = ModelError::Interrupted {
                        detail: "the stream ended before the reply was complete".into(),
                    };
                    return Ok(Ending::model_failed(error, stage));
                }
            };
            if stage == Stage::Model && !matches!(event, ModelEvent::Completed { .. }) {
                stage = Stage::Stream;
                let reasoning = matches!(event, ModelEvent::ReasoningDelta(_));
                self.step(turn, StepDetail::FirstToken { reasoning })
                    .await?;
                self.advance(turn, TurnStatus::Streaming).await?;
            }
            match event {
                ModelEvent::TextDelta(text) => {
                    self.append(turn, progress, text).await;
                    if saved_at.elapsed() >= SAVE_EVERY {
                        shared.store.save_partial(&turn.id, &progress.reply).await?;
                        saved_at = Instant::now();
                    }
                }
                ModelEvent::ReasoningDelta(text) => progress.reasoning.push_str(&text),
                ModelEvent::Completed { finish, usage } => {
                    if progress.reply.trim().is_empty() {
                        let error = ModelError::InvalidResponse {
                            detail: format!("the reply was empty (finish: {})", finish.as_str()),
                        };
                        return Ok(Ending::model_failed(error, stage));
                    }
                    return Ok(Ending::Completed(finish, usage));
                }
            }
        }
    }

    async fn append(&self, turn: &TurnView, progress: &mut Progress, text: String) {
        let offset = progress.reply_utf16;
        progress.reply.push_str(&text);
        progress.reply_utf16 += text.encode_utf16().count() as u32;
        // Update and announce under one lock, so a snapshot never falls behind
        // the deltas a new subscriber will receive after it.
        let mut active = self.active().await;
        if let Some(running) = active.running.get_mut(&turn.id) {
            running.reply.push_str(&text);
        }
        self.emit(Event::Delta {
            turn_id: turn.id.clone(),
            conversation_id: turn.conversation_id.clone(),
            offset,
            text,
        });
    }

    async fn finish(
        &self,
        turn: &TurnView,
        progress: &Progress,
        ending: Ending,
    ) -> Result<(), EngineError> {
        let reasoning = progress.reasoning.clone();
        let (status, error, usage, step) = match ending {
            Ending::Completed(finish, usage) => (
                TurnStatus::Completed,
                None,
                usage,
                StepDetail::Completed {
                    finish: finish.as_str().to_owned(),
                    usage,
                    reply: progress.reply.clone(),
                    reasoning,
                },
            ),
            Ending::Cancelled(stage) => (
                TurnStatus::Cancelled,
                None,
                None,
                StepDetail::Cancelled { stage, reasoning },
            ),
            Ending::Failed(error, response) => (
                TurnStatus::Failed,
                Some(error.clone()),
                None,
                StepDetail::Failed {
                    error,
                    response,
                    reasoning,
                },
            ),
        };
        let outcome = Outcome {
            status,
            reply: &progress.reply,
            error: error.as_ref(),
            usage,
        };
        let (turn, step) = self
            .shared
            .store
            .finish_turn(&turn.id, &outcome, step)
            .await?;
        self.emit_step(&turn, step);
        self.emit(Event::TurnStatus(turn));
        Ok(())
    }

    async fn step(&self, turn: &TurnView, detail: StepDetail) -> Result<(), EngineError> {
        let step = self.shared.store.add_step(turn, detail).await?;
        self.emit_step(turn, step);
        Ok(())
    }

    async fn advance(&self, turn: &TurnView, status: TurnStatus) -> Result<(), EngineError> {
        self.shared.store.set_status(&turn.id, status).await?;
        self.emit_status(turn, status);
        Ok(())
    }

    fn emit_status(&self, turn: &TurnView, status: TurnStatus) {
        self.emit(Event::TurnStatus(TurnView {
            status,
            ..turn.clone()
        }));
    }
}
