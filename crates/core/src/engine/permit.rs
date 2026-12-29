//! Who has to agree before a tool runs. A command needs two: the user, and a
//! reviewer who does not say no.

use std::{collections::HashMap, time::Duration};

use loki_protocol::{Answer, Question, StepDetail, ToolRequest, TurnStatus, TurnView, Verdict};
use tokio::{sync::oneshot, time::Instant};

use super::{Active, Engine, EngineError, Event};
use crate::{
    now_ms,
    slots::{Case, Change, Opinion, Permission, Proposal, Role},
};

/// How long "for a while" is.
const TRUST_MINUTES: u64 = 15;
/// How many of the user's messages a reviewer reads, and how much of each.
const SAID: usize = 6;
const SAID_CHARS: usize = 600;

/// The user's answer to a question.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reply {
    pub allow: bool,
    pub lasting: bool,
    /// The device it was given on.
    pub device: String,
    /// The screen of that device, when that was the question. Never kept.
    pub picture: Option<Vec<u8>>,
}

pub(super) struct Waiting {
    pub question: Question,
    pub answer: oneshot::Sender<Reply>,
}

pub(super) enum Decision {
    Run,
    /// Look at what the user showed. `None` when the yes came without it.
    Look(Option<Vec<u8>>),
    Declined,
    Blocked(String),
}

/// Measured on two clocks, and over when either says so: one stands still
/// while the computer sleeps, the other can be set back.
#[derive(Clone, Copy)]
struct Trust {
    until: Instant,
    until_ms: i64,
}

impl Trust {
    fn begin() -> Self {
        let length = Duration::from_secs(TRUST_MINUTES * 60);
        Self {
            until: Instant::now() + length,
            until_ms: now_ms() + length.as_millis() as i64,
        }
    }

    fn left_ms(&self) -> Option<i64> {
        let left = self.until.checked_duration_since(Instant::now())?;
        let left = (left.as_millis() as i64).min(self.until_ms - now_ms());
        (left > 0).then_some(left)
    }
}

/// What a yes for a while is good for. One never covers the other.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Scope {
    Commands,
    Files,
}

/// How much longer each may go on without asking.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Trusts {
    pub commands_ms: Option<i64>,
    pub files_ms: Option<i64>,
}

/// Conversations where something may happen for a while without asking. Only
/// ever in memory, so a restart ends them all.
#[derive(Default)]
pub(super) struct Trusted(HashMap<(String, Scope), Trust>);

impl Trusted {
    fn left_ms(&self, conversation_id: &str, scope: Scope) -> Option<i64> {
        self.0.get(&(conversation_id.to_owned(), scope))?.left_ms()
    }

    pub fn left(&mut self, conversation_id: &str) -> Trusts {
        self.0.retain(|_, trust| trust.left_ms().is_some());
        Trusts {
            commands_ms: self.left_ms(conversation_id, Scope::Commands),
            files_ms: self.left_ms(conversation_id, Scope::Files),
        }
    }

    pub fn end(&mut self, conversation_id: &str) -> bool {
        let before = self.0.len();
        self.0.retain(|(id, _), _| id != conversation_id);
        self.0.len() < before
    }
}

fn clip(text: &str) -> String {
    text.chars().take(SAID_CHARS).collect()
}

impl Active {
    fn pending_extra_tool(&self, turn_id: &str, call_id: &str) -> bool {
        let Some(waiting) = self
            .running
            .get(turn_id)
            .and_then(|turn| turn.waiting.as_ref())
        else {
            return false;
        };
        let call = &waiting.question.call;
        call.call_id == call_id
            && (call.name.starts_with("mcp_") || call.name.starts_with("skill_"))
    }
}

impl Engine {
    /// Whether this exact call is awaiting approval for a skill or MCP tool.
    /// Use [`Engine::answer_tool_checked`] to enforce access when answering.
    pub async fn pending_extra_tool(&self, turn_id: &str, call_id: &str) -> bool {
        self.active().await.pending_extra_tool(turn_id, call_id)
    }

    /// The user's answer to a question. Does nothing when nobody waits for it.
    pub async fn answer_tool(&self, turn_id: &str, call_id: &str, reply: Reply) {
        self.answer_tool_checked(turn_id, call_id, reply, true)
            .await;
    }

    /// Check access and answer under one lock. Returns false only for a forbidden
    /// approval, leaving the question pending. Stale replies remain harmless.
    pub async fn answer_tool_checked(
        &self,
        turn_id: &str,
        call_id: &str,
        reply: Reply,
        can_approve_extra: bool,
    ) -> bool {
        let mut active = self.active().await;
        if reply.allow && !can_approve_extra && active.pending_extra_tool(turn_id, call_id) {
            return false;
        }
        let Some(running) = active.running.get_mut(turn_id) else {
            return true;
        };
        let conversation_id = running.conversation_id.clone();
        let Some(waiting) = running
            .waiting
            .take_if(|waiting| waiting.question.call.call_id == call_id)
        else {
            return true;
        };
        // Only where it was offered, whatever the app asked for.
        let lasting = reply.allow && reply.lasting && waiting.question.may_last;
        if lasting {
            let scope = match waiting.question.change {
                Some(_) => Scope::Files,
                None => Scope::Commands,
            };
            let key = (conversation_id.clone(), scope);
            active.trusted.0.insert(key, Trust::begin());
            self.emit(Event::TrustChanged {
                left: active.trusted.left(&conversation_id),
                conversation_id,
            });
        }
        let _ = waiting.answer.send(Reply { lasting, ..reply });
        true
    }

    /// Everything asks again from now on.
    pub async fn end_trust(&self, conversation_id: &str) {
        if self.active().await.trusted.end(conversation_id) {
            self.emit(Event::TrustChanged {
                conversation_id: conversation_id.to_owned(),
                left: Trusts::default(),
            });
        }
    }

    /// What another device sent never runs on a yes that was given here.
    async fn is_at_host(&self, turn: &TurnView) -> bool {
        self.active().await.at_host.contains(&turn.id)
    }

    async fn is_trusted(&self, turn: &TurnView, scope: Scope) -> bool {
        let active = self.active().await;
        let left = active.trusted.left_ms(&turn.conversation_id, scope);
        left.is_some()
    }

    /// Shown as it will be, and undone from the copy the tool keeps, so the
    /// user is all it takes.
    async fn change_file(
        &self,
        turn: &TurnView,
        call: ToolRequest,
        change: Change,
    ) -> Result<Decision, EngineError> {
        let may_last = change.may_last && self.is_at_host(turn).await;
        if may_last && self.is_trusted(turn, Scope::Files).await {
            let step = StepDetail::ToolAnswered {
                call_id: call.call_id,
                answer: Answer::Standing,
                device: String::new(),
            };
            self.step(turn, step).await?;
            return Ok(Decision::Run);
        }
        let question = Question {
            call,
            risk: None,
            doubt: None,
            may_last,
            change: Some(change.shown),
        };
        self.only_ask(turn, question).await
    }

    pub(super) async fn decide(
        &self,
        turn: &TurnView,
        call: ToolRequest,
        permission: Permission,
    ) -> Result<Decision, EngineError> {
        match permission {
            Permission::Free => Ok(Decision::Run),
            Permission::User => self.only_ask(turn, plain(call)).await,
            Permission::Screen => self.ask_to_look(turn, call).await,
            Permission::Change(change) => self.change_file(turn, call, change).await,
            Permission::Both(proposal) => {
                let decision = self.two_locks(turn, call, proposal).await?;
                if matches!(decision, Decision::Blocked(_)) {
                    // Whatever led here should not go on unasked.
                    self.end_trust(&turn.conversation_id).await;
                }
                Ok(decision)
            }
        }
    }

    async fn two_locks(
        &self,
        turn: &TurnView,
        call: ToolRequest,
        proposal: Proposal,
    ) -> Result<Decision, EngineError> {
        let is_proven = self
            .shared
            .parts
            .guard
            .as_ref()
            .is_some_and(|guard| guard.is_proven);
        let question = Question {
            call,
            risk: proposal.risk,
            doubt: None,
            may_last: is_proven && proposal.risk.is_none() && self.is_at_host(turn).await,
            change: None,
        };
        if question.may_last && self.is_trusted(turn, Scope::Commands).await {
            self.review_first(turn, question, proposal).await
        } else {
            self.ask_and_review(turn, question, proposal).await
        }
    }

    /// Under a standing yes, only a clear yes from the reviewer runs unasked.
    async fn review_first(
        &self,
        turn: &TurnView,
        question: Question,
        proposal: Proposal,
    ) -> Result<Decision, EngineError> {
        self.advance(turn, TurnStatus::Reviewing).await?;
        let opinion = self.review(turn, proposal).await?;
        self.reviewed(turn, &question, opinion.as_ref()).await?;
        let doubt = match opinion {
            Some(Ok(Opinion { verdict, why })) => match verdict {
                Verdict::Deny => return Ok(Decision::Blocked(why)),
                // Taken back or run out while the reviewer was thinking.
                Verdict::Allow if !self.is_trusted(turn, Scope::Commands).await => None,
                Verdict::Allow => {
                    let step = StepDetail::ToolAnswered {
                        call_id: question.call.call_id,
                        answer: Answer::Standing,
                        device: String::new(),
                    };
                    self.step(turn, step).await?;
                    return Ok(Decision::Run);
                }
                Verdict::Ask => Some(why),
            },
            Some(Err(_)) => Some(String::new()),
            None => None,
        };
        self.only_ask(turn, Question { doubt, ..question }).await
    }

    async fn only_ask(&self, turn: &TurnView, question: Question) -> Result<Decision, EngineError> {
        let call_id = question.call.call_id.clone();
        let answered = self.open_question(turn, question).await?;
        let Ok(reply) = answered.await else {
            return Ok(Decision::Declined);
        };
        self.answered(turn, &call_id, reply).await
    }

    /// The only question where a picture that comes with the answer counts.
    async fn ask_to_look(
        &self,
        turn: &TurnView,
        call: ToolRequest,
    ) -> Result<Decision, EngineError> {
        let call_id = call.call_id.clone();
        let answered = self.open_question(turn, plain(call)).await?;
        let Ok(mut reply) = answered.await else {
            return Ok(Decision::Declined);
        };
        let picture = reply.picture.take();
        Ok(match self.answered(turn, &call_id, reply).await? {
            Decision::Run => Decision::Look(picture),
            decision => decision,
        })
    }

    /// The reviewer reads while the user does, so a yes rarely waits for it.
    async fn ask_and_review(
        &self,
        turn: &TurnView,
        question: Question,
        proposal: Proposal,
    ) -> Result<Decision, EngineError> {
        let call_id = question.call.call_id.clone();
        let mut answered = self.open_question(turn, question.clone()).await?;
        let review = self.review(turn, proposal);
        tokio::pin!(review);

        let opinion = tokio::select! {
            biased;
            reply = &mut answered => {
                let Ok(reply) = reply else { return Ok(Decision::Declined) };
                let decision = self.answered(turn, &call_id, reply).await?;
                if !matches!(decision, Decision::Run) {
                    return Ok(decision);
                }
                self.advance(turn, TurnStatus::Reviewing).await?;
                let opinion = review.await?;
                self.reviewed(turn, &question, opinion.as_ref()).await?;
                return Ok(match denied(opinion) {
                    Some(why) => Decision::Blocked(why),
                    None => Decision::Run,
                });
            }
            opinion = &mut review => opinion?,
        };
        self.reviewed(turn, &question, opinion.as_ref()).await?;
        let doubt = match opinion {
            Some(Ok(Opinion { verdict, why })) => match verdict {
                Verdict::Deny => {
                    self.withdraw_question(turn).await;
                    return Ok(Decision::Blocked(why));
                }
                Verdict::Ask => Some(why),
                Verdict::Allow => None,
            },
            Some(Err(_)) => Some(String::new()),
            None => None,
        };
        if doubt.is_some() {
            self.add_doubt(turn, doubt).await;
        }
        let Ok(reply) = answered.await else {
            return Ok(Decision::Declined);
        };
        self.answered(turn, &call_id, reply).await
    }

    async fn answered(
        &self,
        turn: &TurnView,
        call_id: &str,
        reply: Reply,
    ) -> Result<Decision, EngineError> {
        let answer = match (reply.allow, reply.lasting) {
            (false, _) => Answer::No,
            (true, false) => Answer::Once,
            (true, true) => Answer::Lasting,
        };
        let step = StepDetail::ToolAnswered {
            call_id: call_id.to_owned(),
            answer,
            device: reply.device,
        };
        self.step(turn, step).await?;
        Ok(if reply.allow {
            Decision::Run
        } else {
            Decision::Declined
        })
    }

    /// `None` when there is no reviewer. One that fails has not agreed.
    async fn review(
        &self,
        turn: &TurnView,
        proposal: Proposal,
    ) -> Result<Option<Result<Opinion, String>>, EngineError> {
        let Some(guard) = &self.shared.parts.guard else {
            return Ok(None);
        };
        let history = self
            .shared
            .parts
            .store
            .history_before(&turn.conversation_id, turn.position)
            .await?;
        let mut said: Vec<String> = history
            .iter()
            .rev()
            .filter(|message| message.role == Role::User)
            .take(SAID - 1)
            .map(|message| clip(&message.content))
            .collect();
        said.reverse();
        said.push(clip(&turn.user_text));
        let opinion = guard.reviewer.review(&Case { said, proposal }).await;
        Ok(Some(opinion.map_err(|error| {
            tracing::warn!(%error, "the reviewer gave no verdict");
            error.to_string()
        })))
    }

    async fn reviewed(
        &self,
        turn: &TurnView,
        question: &Question,
        opinion: Option<&Result<Opinion, String>>,
    ) -> Result<(), EngineError> {
        let (Some(guard), Some(opinion)) = (&self.shared.parts.guard, opinion) else {
            return Ok(());
        };
        let (verdict, why) = match opinion {
            Ok(opinion) => (opinion.verdict, opinion.why.clone()),
            Err(problem) => (Verdict::Ask, problem.clone()),
        };
        let step = StepDetail::ToolReviewed {
            call_id: question.call.call_id.clone(),
            verdict,
            why,
            reviewer: guard.reviewer.name(),
        };
        self.step(turn, step).await
    }

    /// Waits as long as it takes; stopping the turn ends the wait too.
    async fn open_question(
        &self,
        turn: &TurnView,
        question: Question,
    ) -> Result<oneshot::Receiver<Reply>, EngineError> {
        let (answer, answered) = oneshot::channel();
        let store = &self.shared.parts.store;
        store
            .set_status(&turn.id, TurnStatus::AwaitingApproval)
            .await?;
        let mut active = self.active().await;
        if let Some(running) = active.running.get_mut(&turn.id) {
            let question = question.clone();
            running.waiting = Some(Waiting { question, answer });
        }
        self.show_question(turn, question);
        Ok(answered)
    }

    fn show_question(&self, turn: &TurnView, question: Question) {
        self.emit(Event::TurnStatus(TurnView {
            status: TurnStatus::AwaitingApproval,
            pending: Some(question),
            ..turn.clone()
        }));
    }

    async fn add_doubt(&self, turn: &TurnView, doubt: Option<String>) {
        let mut active = self.active().await;
        let running = active.running.get_mut(&turn.id);
        // Gone when the answer came in just now.
        if let Some(waiting) = running.and_then(|running| running.waiting.as_mut()) {
            waiting.question.doubt = doubt;
            let question = waiting.question.clone();
            self.show_question(turn, question);
        }
    }

    async fn withdraw_question(&self, turn: &TurnView) {
        let mut active = self.active().await;
        if let Some(running) = active.running.get_mut(&turn.id) {
            running.waiting = None;
        }
    }
}

/// A question that each time stands for itself.
fn plain(call: ToolRequest) -> Question {
    Question {
        call,
        risk: None,
        doubt: None,
        may_last: false,
        change: None,
    }
}

fn denied(opinion: Option<Result<Opinion, String>>) -> Option<String> {
    match opinion {
        Some(Ok(Opinion {
            verdict: Verdict::Deny,
            why,
        })) => Some(why),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::Running;

    #[test]
    fn an_extra_tool_must_match_the_live_turn_and_call() {
        let mut active = Active::default();
        for name in ["skill_read", "mcp_search", "read_file", "other_mcp_search"] {
            let (answer, _receiver) = oneshot::channel();
            let question = plain(ToolRequest {
                call_id: "call".into(),
                name: name.into(),
                arguments: serde_json::Value::Null,
            });
            active.running.insert(
                "turn".into(),
                Running {
                    conversation_id: "chat".into(),
                    cancel: tokio_util::sync::CancellationToken::new(),
                    reply: String::new(),
                    waiting: Some(Waiting { question, answer }),
                },
            );
            assert!(!active.idle_for(Duration::ZERO));
            assert!(!active.pending_extra_tool("other", "call"));
            assert!(!active.pending_extra_tool("turn", "previous"));
            assert_eq!(
                active.pending_extra_tool("turn", "call"),
                matches!(name, "skill_read" | "mcp_search")
            );
            assert!(
                active
                    .running
                    .get_mut("turn")
                    .unwrap()
                    .waiting
                    .take()
                    .is_some()
            );
            assert!(!active.pending_extra_tool("turn", "call"));
            // Answering the question still leaves the tool running.
            assert!(!active.idle_for(Duration::ZERO));
        }
    }
}
