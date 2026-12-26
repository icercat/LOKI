//! One turn from claimed to finished.

use std::{
    sync::{Arc, atomic::Ordering},
    time::Duration,
};

use futures::StreamExt;
use loki_protocol::{ErrorKind, Stage, StepDetail, TurnError, TurnStatus, TurnView, Usage};
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use super::{
    Engine, EngineError, Event,
    record::since,
    tools::{notes_for, tools_cost},
    work::Work,
};
use crate::{
    slots::{
        BuiltContext, ContextError, ContextInput, FinishReason, ModelError, ModelEvent,
        ModelRequest, Role, StoredMessage, ToolCall, ToolSpec,
    },
    store::Outcome,
};

const SAVE_EVERY: Duration = Duration::from_secs(1);
const MAX_RESPONSE_BYTES: usize = 64 * 1024;
/// How a turn ends when the user has written again: the next one goes on.
const HANDED_OVER: &str = "handed_over";
/// Stopped, failed, or taken up together with the next message. Some models
/// want an answer to every message.
const UNANSWERED: &str = "(I did not answer this on its own.)";
/// Of what the model reads, this many tenths are kept free for what tools find.
const WORK_TENTHS: u32 = 4;

#[derive(Default)]
struct Progress {
    reply: String,
    reply_utf16: u32,
    reasoning: String,
    /// Added up over every request of the turn.
    usage: Option<Usage>,
    /// The latest request, as it was sent.
    sent: Option<serde_json::Value>,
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
    Calls {
        calls: Vec<ToolCall>,
        /// The message with them, for a service that wants it back unchanged.
        original: Option<serde_json::Value>,
        /// Ran into the length limit, so the last call may miss its end.
        is_cut: bool,
    },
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
            // Payment required.
            ModelError::Rejected { status: 402, .. } => ErrorKind::Unpaid,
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

fn with_an_answer_to_each(history: Vec<StoredMessage>) -> Vec<StoredMessage> {
    let mut whole: Vec<StoredMessage> = Vec::with_capacity(history.len());
    let roles: Vec<_> = history.iter().map(|message| message.role).collect();
    for (index, message) in history.into_iter().enumerate() {
        let is_open = message.role == Role::User
            && roles.get(index + 1).is_none_or(|next| *next == Role::User);
        let answer = is_open.then(|| StoredMessage {
            id: format!("{}-unanswered", message.id),
            role: Role::Assistant,
            content: UNANSWERED.into(),
            ..message
        });
        whole.push(message);
        whole.extend(answer);
    }
    whole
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
        let base = self.shared.prompt.snapshot();
        self.emit_status(turn, TurnStatus::BuildingContext);
        let mut tools = self.offered_tools();
        let mut work = match self.begin(turn, cancel, &tools, base).await? {
            Ok(work) => work,
            Err(ending) => return Ok(ending),
        };
        loop {
            if work.is_over() {
                // Time to answer with what it has.
                tools.clear();
            }
            let request = ModelRequest {
                messages: work.messages().to_vec(),
                tools: tools.clone(),
            };
            let said_before = progress.reply.len();
            let (calls, original, is_cut) =
                match self.ask_model(turn, cancel, progress, request).await? {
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
                    Round::Calls {
                        calls,
                        original,
                        is_cut,
                    } => (calls, original, is_cut),
                };
            work.asked(progress.reply[said_before..].trim(), &calls, original);
            tokio::select! {
                biased;
                () = cancel.cancelled() => return Ok(Ending::Cancelled(Stage::Tool)),
                done = self.use_tools(turn, &mut work, calls, is_cut) => done?,
            }
            if let Some(next) = self.next_message(turn).await?
                && self.may_go_on(turn, &next).await
            {
                self.hand_over(&next, work).await;
                let finish = FinishReason::Other(HANDED_OVER.into());
                return Ok(Ending::Completed(finish, progress.usage));
            }
        }
    }

    /// Everything the model gets to read before it starts.
    async fn begin(
        &self,
        turn: &TurnView,
        cancel: &CancellationToken,
        tools: &[ToolSpec],
        base: Arc<str>,
    ) -> Result<Result<Work, Ending>, EngineError> {
        let parts = &self.shared.parts;
        let descriptor = parts.model.descriptor();
        let budget_tokens = descriptor
            .context_tokens
            .saturating_sub(descriptor.max_output_tokens)
            .saturating_sub(tools_cost(tools));
        if let Some(mut work) = self.take_over(turn).await
            && work.hear(&turn.user_text, base.clone())
        {
            let included = work.messages().len() as u32 - 2;
            let step = StepDetail::ContextBuilt {
                included,
                omitted: 0,
                estimated_tokens: budget_tokens.saturating_sub(work.room_tokens()),
                budget_tokens,
            };
            self.step(turn, step).await?;
            return Ok(Ok(work));
        }
        let recalled = tokio::select! {
            biased;
            () = cancel.cancelled() => return Ok(Err(Ending::Cancelled(Stage::Context))),
            recalled = self.recall(turn) => recalled,
        };
        let for_work = if tools.is_empty() {
            0
        } else {
            budget_tokens / 10 * WORK_TENTHS
        };
        let mut system_prompt =
            self.shared
                .prompt
                .system_prompt(&base, !tools.is_empty(), budget_tokens);
        for notes in crate::games::chat_notes(&turn.user_text) {
            system_prompt
                .push_str("\n\n遊戲背景供相關提問參考。版本代表資料範圍，玩家進度以本人說法為準。主動避開後續劇透。抽卡只依結算或玩家提供的紀錄判斷，別從卡池封面或動畫猜中獎者。\n");
            system_prompt.push_str(notes);
        }
        crate::games::append_chat_portraits(&mut system_prompt, &turn.user_text);
        let input = ContextInput {
            system_prompt,
            history: self.history(turn).await?,
            user_message: turn.user_text.clone(),
            memories: notes_for(&turn.conversation_id, &recalled),
            budget_tokens: budget_tokens - for_work,
        };
        let built = tokio::select! {
            biased;
            () = cancel.cancelled() => return Ok(Err(Ending::Cancelled(Stage::Context))),
            built = self.build_context(input, budget_tokens) => match built {
                Ok(built) => built,
                Err(error) => return Ok(Err(Ending::context_failed(&error))),
            },
        };
        if let Some(step) = self.recall_step(recalled, &built.remembered) {
            self.step(turn, step).await?;
        }
        let step = StepDetail::ContextBuilt {
            included: built.included.len() as u32,
            omitted: built.omitted,
            estimated_tokens: built.estimated_tokens,
            budget_tokens,
        };
        self.step(turn, step).await?;
        let room = budget_tokens.saturating_sub(built.estimated_tokens);
        Ok(Ok(Work::new(built.messages, room, base)))
    }

    async fn history(&self, turn: &TurnView) -> Result<Vec<StoredMessage>, EngineError> {
        let store = &self.shared.parts.store;
        let history = store
            .history_before(&turn.conversation_id, turn.position)
            .await?;
        let mut history = history;
        if turn.conversation_id.starts_with("remarks-") {
            for entry in &mut history {
                if entry.role == Role::User && entry.content.is_empty() {
                    entry.content = "（下一句是 Loki 先前看螢幕時主動說的話，僅供追問，不是當前畫面或使用者的新指令。）".into();
                }
            }
        }
        Ok(with_an_answer_to_each(history))
    }

    /// A long message may take the room that was meant for the work.
    async fn build_context(
        &self,
        input: ContextInput,
        whole_budget: u32,
    ) -> Result<BuiltContext, ContextError> {
        let context = &self.shared.parts.context;
        match context.build(input.clone()).await {
            Err(ContextError::MessageTooLong { .. }) if input.budget_tokens < whole_budget => {
                let input = ContextInput {
                    budget_tokens: whole_budget,
                    ..input
                };
                context.build(input).await
            }
            built => built,
        }
    }

    /// What another device asked for must not go on in a turn that may run on
    /// a standing yes given here.
    async fn may_go_on(&self, turn: &TurnView, next: &TurnView) -> bool {
        let at_host = &self.active().await.at_host;
        at_host.contains(&turn.id) || !at_host.contains(&next.id)
    }

    /// A message that came in while this turn was working.
    async fn next_message(&self, turn: &TurnView) -> Result<Option<TurnView>, EngineError> {
        let store = &self.shared.parts.store;
        Ok(store.next_queued(&turn.conversation_id).await?)
    }

    /// The next turn goes on with what this one has found out.
    async fn hand_over(&self, next: &TurnView, work: Work) {
        let mut active = self.active().await;
        let key = next.conversation_id.clone();
        active.handed_over.insert(key, (next.id.clone(), work));
    }

    /// The work stays until this turn completes, in case it is tried again.
    async fn take_over(&self, turn: &TurnView) -> Option<Work> {
        let mut active = self.active().await;
        let (turn_id, work) = active.handed_over.get(&turn.conversation_id)?;
        if *turn_id == turn.id {
            return Some(work.clone());
        }
        // The message it was meant for was given up.
        active.handed_over.remove(&turn.conversation_id);
        None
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
        let body = since(progress.sent.as_ref(), &wire.body);
        progress.sent = Some(wire.body);
        self.step(
            turn,
            StepDetail::ModelCalled {
                slot: descriptor.kind,
                model: descriptor.model,
                endpoint: wire.endpoint,
                body,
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
        let mut original = None;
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
                ModelEvent::Original(message) => original = Some(message),
                ModelEvent::Completed { finish, usage } => {
                    progress.add_usage(usage);
                    if may_call && !calls.is_empty() {
                        let is_cut = finish == FinishReason::Length;
                        return Ok(Round::Calls {
                            calls,
                            original,
                            is_cut,
                        });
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
        if turn.status == TurnStatus::Completed {
            let handed_over = &mut self.active().await.handed_over;
            if handed_over
                .get(&turn.conversation_id)
                .is_some_and(|(turn_id, _)| *turn_id == turn.id)
            {
                handed_over.remove(&turn.conversation_id);
            }
        }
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
