//! One turn from claimed to finished.

use std::{sync::atomic::Ordering, time::Duration};

use futures::StreamExt;
use loki_protocol::{ErrorKind, Stage, StepDetail, TurnError, TurnStatus, TurnView, Usage};
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use super::{
    Engine, EngineError, Event,
    tools::{clip, notes_for, tools_cost},
};
use crate::{
    slots::{
        ContextError, ContextInput, FinishReason, ModelError, ModelEvent, ModelMessage,
        ModelRequest, Role, ToolCall,
    },
    store::Outcome,
};

const SAVE_EVERY: Duration = Duration::from_secs(1);
const MAX_RESPONSE_BYTES: usize = 64 * 1024;
/// Enough for real work, few enough to stop a model that goes in circles.
const MAX_TOOL_ROUNDS: u32 = 8;
const MAX_RESULT_CHARS: usize = 6_000;

#[derive(Default)]
struct Progress {
    reply: String,
    reply_utf16: u32,
    reasoning: String,
    /// Added up over every request of the turn.
    usage: Option<Usage>,
}

impl Progress {
    fn add_usage(&mut self, usage: Option<Usage>) {
        let Some(new) = usage else { return };
        let old = self.usage.unwrap_or(Usage {
            prompt_tokens: 0,
            output_tokens: 0,
        });
        self.usage = Some(Usage {
            prompt_tokens: old.prompt_tokens.saturating_add(new.prompt_tokens),
            output_tokens: old.output_tokens.saturating_add(new.output_tokens),
        });
    }
}

/// How one request to the model ended.
enum Round {
    Calls(Vec<ToolCall>),
    Ended(Ending),
}

impl From<Ending> for Round {
    fn from(ending: Ending) -> Self {
        Self::Ended(ending)
    }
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
            ModelError::ToolsUnsupported => ErrorKind::ToolsUnsupported,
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
        let parts = &self.shared.parts;
        self.emit_status(turn, TurnStatus::BuildingContext);

        let descriptor = parts.model.descriptor();
        let mut tools = self.offered_tools();
        let budget_tokens = descriptor
            .context_tokens
            .saturating_sub(descriptor.max_output_tokens)
            .saturating_sub(tools_cost(&tools));
        let recalled = tokio::select! {
            biased;
            () = cancel.cancelled() => return Ok(Ending::Cancelled(Stage::Context)),
            recalled = self.recall(turn) => recalled,
        };
        let input = ContextInput {
            system_prompt: self.system_prompt(!tools.is_empty(), budget_tokens),
            history: parts
                .store
                .history_before(&turn.conversation_id, turn.position)
                .await?,
            user_message: turn.user_text.clone(),
            memories: notes_for(&turn.conversation_id, &recalled),
            budget_tokens,
        };
        let built = tokio::select! {
            biased;
            () = cancel.cancelled() => return Ok(Ending::Cancelled(Stage::Context)),
            built = parts.context.build(input) => match built {
                Ok(built) => built,
                Err(error) => return Ok(Ending::context_failed(&error)),
            },
        };
        if let Some(step) = self.recall_step(recalled, &built.remembered) {
            self.step(turn, step).await?;
        }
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

        let mut messages = built.messages;
        // CJK takes about two tokens a character, so this many always fit.
        let mut room = (budget_tokens.saturating_sub(built.estimated_tokens) / 2) as usize;
        let mut rounds = 0;
        loop {
            if rounds == MAX_TOOL_ROUNDS {
                // Time to answer with what it has.
                tools.clear();
            }
            let request = ModelRequest {
                messages: messages.clone(),
                tools: tools.clone(),
            };
            let said_before = progress.reply.len();
            let calls = match self.ask_model(turn, cancel, progress, request).await? {
                Round::Ended(Ending::Failed(error, response))
                    if error.kind == ErrorKind::ToolsUnsupported && !tools.is_empty() =>
                {
                    tracing::warn!(?response, "the model takes no tools, asking without them");
                    self.shared
                        .model_refuses_tools
                        .store(true, Ordering::Relaxed);
                    tools.clear();
                    continue;
                }
                Round::Ended(ending) => return Ok(ending),
                Round::Calls(calls) => calls,
            };
            rounds += 1;
            let said = progress.reply[said_before..].trim().to_owned();
            room = room.saturating_sub(said.chars().count());
            messages.push(ModelMessage {
                tool_calls: calls.clone(),
                ..ModelMessage::new(Role::Assistant, said)
            });
            for call in calls {
                let result = tokio::select! {
                    biased;
                    () = cancel.cancelled() => return Ok(Ending::Cancelled(Stage::Tool)),
                    result = self.use_tool(turn, &call) => result?,
                };
                let result = clip(&result, room.min(MAX_RESULT_CHARS));
                room = room.saturating_sub(result.chars().count());
                messages.push(ModelMessage {
                    tool_call_id: Some(call.id),
                    ..ModelMessage::new(Role::Tool, result)
                });
            }
        }
    }

    /// One request to the model, read to its end.
    async fn ask_model(
        &self,
        turn: &TurnView,
        cancel: &CancellationToken,
        progress: &mut Progress,
        request: ModelRequest,
    ) -> Result<Round, EngineError> {
        let parts = &self.shared.parts;
        let descriptor = parts.model.descriptor();
        let may_call = !request.tools.is_empty();
        let wire = parts.model.wire_request(&request);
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
            () = cancel.cancelled() => return Ok(Ending::Cancelled(Stage::Model).into()),
            opened = parts.model.stream_chat(request) => match opened {
                Ok(stream) => stream,
                Err(error) => return Ok(Ending::model_failed(error, Stage::Model).into()),
            },
        };

        let mut stage = Stage::Model;
        let mut saved_at = Instant::now();
        let mut calls = Vec::new();
        // Keeps what it says now apart from what it said before using a tool.
        let mut gap = if progress.reply.is_empty() {
            ""
        } else {
            "\n\n"
        };
        if !progress.reasoning.is_empty() {
            progress.reasoning.push_str("\n\n");
        }
        loop {
            let next = tokio::select! {
                biased;
                () = cancel.cancelled() => return Ok(Ending::Cancelled(stage).into()),
                next = stream.next() => next,
            };
            let event = match next {
                Some(Ok(event)) => event,
                Some(Err(error)) => return Ok(Ending::model_failed(error, stage).into()),
                None => {
                    let error = ModelError::Interrupted {
                        detail: "the stream ended before the reply was complete".into(),
                    };
                    return Ok(Ending::model_failed(error, stage).into());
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
                    let text = format!("{}{text}", std::mem::take(&mut gap));
                    self.append(turn, progress, text).await;
                    if saved_at.elapsed() >= SAVE_EVERY {
                        parts.store.save_partial(&turn.id, &progress.reply).await?;
                        saved_at = Instant::now();
                    }
                }
                ModelEvent::ReasoningDelta(text) => progress.reasoning.push_str(&text),
                ModelEvent::ToolCall(call) => calls.push(call),
                ModelEvent::Completed { finish, usage } => {
                    progress.add_usage(usage);
                    if may_call && !calls.is_empty() {
                        return Ok(Round::Calls(calls));
                    }
                    if progress.reply.trim().is_empty() {
                        let error = ModelError::InvalidResponse {
                            detail: format!("the reply was empty (finish: {})", finish.as_str()),
                        };
                        return Ok(Ending::model_failed(error, stage).into());
                    }
                    return Ok(Ending::Completed(finish, progress.usage).into());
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
            .parts
            .store
            .finish_turn(&turn.id, &outcome, step)
            .await?;
        self.emit_step(&turn, step);
        if turn.status == TurnStatus::Completed
            && let Some(memories) = self.memories()
        {
            memories.exchange_finished();
        }
        self.emit(Event::TurnStatus(turn));
        Ok(())
    }

    pub(super) async fn step(
        &self,
        turn: &TurnView,
        detail: StepDetail,
    ) -> Result<(), EngineError> {
        let step = self.shared.parts.store.add_step(turn, detail).await?;
        self.emit_step(turn, step);
        Ok(())
    }

    pub(super) async fn advance(
        &self,
        turn: &TurnView,
        status: TurnStatus,
    ) -> Result<(), EngineError> {
        self.shared.parts.store.set_status(&turn.id, status).await?;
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
