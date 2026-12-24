//! The two locks in front of a command: the user, and a reviewer.

use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

use loki_core::{
    Engine, EngineSettings, Event, Guard, Origin, Parts, Reply, new_id,
    slots::{
        Case, ModelError, Opinion, Permission, Proposal, Reviewer, Tool, ToolError, ToolOutput,
        ToolSpec,
    },
    store::NewTurn,
};
use loki_protocol::{
    Answer, Question, Risk, StepDetail, ToolOutcome, TurnStatus, TurnView, Verdict,
};
use loki_providers::{HeuristicCounter, RecentMessages, Scripted, ScriptedConfig};
use loki_stores::Sqlite;
use serde_json::{Value, json};
use tokio::sync::broadcast::Receiver;

const SCRIPT: &str = r#"
[[reply]]
match = "tidy"
text = "no tools"
tool = { name = "run", arguments = { command = "rm x" }, then = "got {result}" }

[[reply]]
match = "vague"
text = "no tools"
tool = { name = "run", arguments = { }, then = "got {result}" }

[[reply]]
match = "look"
text = "no tools"
tool = { name = "run", arguments = { command = "ls" }, then = "got {result}" }

[[reply]]
text = "echo"
"#;

#[derive(Default)]
struct Runner {
    ran: AtomicUsize,
}

#[async_trait::async_trait]
impl Tool for Runner {
    fn spec(&self) -> Option<ToolSpec> {
        Some(ToolSpec {
            name: "run".into(),
            description: "test".into(),
            parameters: json!({"type": "object"}),
        })
    }

    fn permission(&self, arguments: &Value) -> Result<Permission, ToolError> {
        let Some(command) = arguments["command"].as_str() else {
            return Err(ToolError("say why".into()));
        };
        Ok(Permission::Both(Proposal {
            command: command.into(),
            folder: "/code".into(),
            reason: "看看有什麼".into(),
            shell: "sh".into(),
            risk: command.starts_with("rm").then_some(Risk::Deletes),
        }))
    }

    async fn call(&self, _: Value) -> Result<ToolOutput, ToolError> {
        self.ran.fetch_add(1, Ordering::SeqCst);
        Ok(String::from("done").into())
    }
}

/// Answers the same every time, after a while. `None` never manages to.
struct Judge {
    verdict: Mutex<Option<Verdict>>,
    after: Duration,
    seen: Mutex<Vec<Case>>,
}

#[async_trait::async_trait]
impl Reviewer for Judge {
    fn name(&self) -> String {
        "judge".into()
    }

    async fn review(&self, case: &Case) -> Result<Opinion, ModelError> {
        self.seen.lock().unwrap().push(case.clone());
        tokio::time::sleep(self.after).await;
        let verdict = *self.verdict.lock().unwrap();
        verdict
            .map(|verdict| Opinion {
                verdict,
                why: "因為".into(),
            })
            .ok_or(ModelError::Unauthorized)
    }
}

struct Room {
    engine: Engine,
    events: Receiver<Event>,
    conversation: String,
    runner: Arc<Runner>,
    judge: Arc<Judge>,
}

const SOON: Duration = Duration::from_millis(10);
const LATE: Duration = Duration::from_secs(30);

async fn room(verdict: Option<Verdict>, after: Duration, is_proven: bool) -> Room {
    let runner = Arc::<Runner>::default();
    let judge = Arc::new(Judge {
        verdict: Mutex::new(verdict),
        after,
        seen: Mutex::default(),
    });
    let config: ScriptedConfig = toml::from_str("").unwrap();
    let engine = Engine::new(
        Parts {
            store: Arc::new(Sqlite::in_memory().unwrap()),
            model: Arc::new(Scripted::from_script(config, SCRIPT).unwrap()),
            context: Arc::new(RecentMessages::new(Box::new(HeuristicCounter))),
            tools: vec![Arc::clone(&runner) as _],
            memories: None,
            guard: Some(Guard {
                reviewer: Arc::clone(&judge) as _,
                is_proven,
            }),
            dreamer: None,
        },
        EngineSettings {
            system_prompt: String::new(),
            components: false,
        },
    );
    Room {
        conversation: engine.create_conversation().await.unwrap().id,
        events: engine.subscribe(),
        engine,
        runner,
        judge,
    }
}

impl Room {
    async fn say_from(&self, text: &str, origin: Origin) -> String {
        let id = new_id();
        let new = NewTurn {
            turn_id: &id,
            conversation_id: &self.conversation,
            text,
            device: "test",
        };
        self.engine.start_turn(&new, origin).await.unwrap();
        id
    }

    async fn say(&self, text: &str) -> String {
        self.say_from(text, Origin::Host).await
    }

    /// The next time the turn stands like this.
    async fn until(&mut self, id: &str, wanted: fn(&TurnView) -> bool) -> TurnView {
        loop {
            if let Event::TurnStatus(turn) = self.events.recv().await.unwrap()
                && turn.id == id
                && wanted(&turn)
            {
                return turn;
            }
        }
    }

    async fn asked(&mut self, id: &str) -> Question {
        let turn = self.until(id, |turn| turn.pending.is_some()).await;
        turn.pending.unwrap()
    }

    async fn answer(&self, id: &str, question: &Question, allow: bool, lasting: bool) {
        let reply = Reply {
            allow,
            lasting,
            device: "test".into(),
            // Means nothing to a command, and opens no lock.
            picture: Some(vec![1]),
        };
        self.engine
            .answer_tool(id, &question.call.call_id, reply)
            .await;
    }

    async fn ended(&mut self, id: &str) -> TurnView {
        self.until(id, |turn| turn.status.is_terminal()).await
    }

    /// Runs one harmless command to its end with a yes for 15 minutes.
    async fn trust(&mut self) {
        let id = self.say("look").await;
        let question = self.asked(&id).await;
        self.answer(&id, &question, true, true).await;
        self.ended(&id).await;
    }

    fn ran(&self) -> usize {
        self.runner.ran.load(Ordering::SeqCst)
    }

    fn rule(&self, verdict: Verdict) {
        *self.judge.verdict.lock().unwrap() = Some(verdict);
    }

    async fn steps(&self, id: &str) -> Vec<StepDetail> {
        let steps = self.engine.store().trace(id).await.unwrap();
        steps.into_iter().map(|step| step.detail).collect()
    }

    async fn left_ms(&self) -> Option<i64> {
        let now = self.engine.snapshot(&self.conversation).await.unwrap();
        now.trusted.commands_ms
    }
}

#[tokio::test(start_paused = true)]
async fn a_command_runs_only_when_both_agree() {
    for (allow, verdict, runs) in [
        (true, Some(Verdict::Allow), true),
        (true, Some(Verdict::Ask), true),
        (true, None, true),
        (true, Some(Verdict::Deny), false),
        (false, Some(Verdict::Allow), false),
        (false, Some(Verdict::Deny), false),
    ] {
        // Whoever is first.
        for after in [SOON, LATE] {
            let mut room = room(verdict, after, true).await;
            let id = room.say("look").await;
            let question = room.asked(&id).await;
            if after == SOON {
                tokio::time::sleep(SOON * 5).await;
            }
            room.answer(&id, &question, allow, false).await;
            let done = room.ended(&id).await;
            assert_eq!(done.status, TurnStatus::Completed);
            assert_eq!(
                room.ran(),
                usize::from(runs),
                "{allow} {verdict:?} {after:?}"
            );
        }
    }
}

#[tokio::test(start_paused = true)]
async fn a_refusal_takes_the_question_away() {
    let mut room = room(Some(Verdict::Deny), SOON, true).await;
    let id = room.say("look").await;
    let question = room.asked(&id).await;
    let done = room.ended(&id).await;
    assert!(done.reply_text.contains("safety reviewer") && done.reply_text.contains("因為"));
    // Too late.
    room.answer(&id, &question, true, true).await;
    assert_eq!((room.ran(), room.left_ms().await), (0, None));

    let steps = room.steps(&id).await;
    assert!(steps.iter().any(|step| matches!(step,
        StepDetail::ToolReviewed { verdict: Verdict::Deny, reviewer, .. } if reviewer == "judge")));
    assert!(steps.iter().any(|step| matches!(
        step,
        StepDetail::ToolFinished {
            outcome: ToolOutcome::Blocked,
            ..
        }
    )));
}

#[tokio::test(start_paused = true)]
async fn the_reviewers_doubt_reaches_the_user() {
    let mut room = room(Some(Verdict::Ask), SOON, true).await;
    let id = room.say("look").await;
    let first = room.asked(&id).await;
    assert_eq!((first.doubt, first.may_last), (None, true));
    let second = room.asked(&id).await;
    assert_eq!(second.doubt.as_deref(), Some("因為"));
    room.answer(&id, &second, false, false).await;
    room.ended(&id).await;
}

#[tokio::test(start_paused = true)]
async fn for_a_while_the_reviewer_alone_decides() {
    let mut room = room(Some(Verdict::Allow), SOON, true).await;
    room.trust().await;
    let left = room.left_ms().await.unwrap();
    assert!((14 * 60_000..=15 * 60_000).contains(&left), "{left}");

    // Allowed: runs without a question.
    let id = room.say("look").await;
    room.ended(&id).await;
    assert_eq!(room.ran(), 2);
    let steps = room.steps(&id).await;
    assert!(steps.iter().any(|step| matches!(
        step,
        StepDetail::ToolAnswered {
            answer: Answer::Standing,
            ..
        }
    )));

    // In doubt: the user decides, and hears why.
    room.rule(Verdict::Ask);
    let id = room.say("look").await;
    let question = room.asked(&id).await;
    assert_eq!(question.doubt.as_deref(), Some("因為"));
    room.answer(&id, &question, false, false).await;
    room.ended(&id).await;

    // No verdict at all is no yes.
    *room.judge.verdict.lock().unwrap() = None;
    let id = room.say("look").await;
    let question = room.asked(&id).await;
    assert_eq!(question.doubt.as_deref(), Some(""));
    room.answer(&id, &question, false, false).await;
    room.ended(&id).await;

    // Refused: nobody is asked.
    room.rule(Verdict::Deny);
    let id = room.say("look").await;
    let turn = room
        .until(&id, |turn| {
            turn.pending.is_some() || turn.status.is_terminal()
        })
        .await;
    assert!(turn.status.is_terminal());
    assert_eq!(
        (room.ran(), room.left_ms().await),
        (2, None),
        "and it is over"
    );
}

#[tokio::test(start_paused = true)]
async fn what_is_risky_asks_again_every_time() {
    let mut room = room(Some(Verdict::Allow), SOON, true).await;
    room.trust().await;
    let id = room.say("tidy").await;
    let question = room.asked(&id).await;
    assert_eq!(
        (question.risk, question.may_last),
        (Some(Risk::Deletes), false)
    );
    // Asking for more than was offered gives a single yes.
    room.engine.end_trust(&room.conversation).await;
    room.answer(&id, &question, true, true).await;
    room.ended(&id).await;
    assert_eq!((room.ran(), room.left_ms().await), (2, None));
}

#[tokio::test(start_paused = true)]
async fn an_unproven_reviewer_makes_no_yes_last() {
    let mut room = room(Some(Verdict::Allow), SOON, false).await;
    let id = room.say("look").await;
    let question = room.asked(&id).await;
    assert!(!question.may_last);
    room.answer(&id, &question, true, true).await;
    room.ended(&id).await;
    assert_eq!(room.left_ms().await, None);
}

#[tokio::test(start_paused = true)]
async fn a_lasting_yes_ends_by_itself_and_on_request() {
    let mut room = room(Some(Verdict::Allow), SOON, true).await;
    room.trust().await;
    tokio::time::sleep(Duration::from_secs(15 * 60 + 1)).await;
    let id = room.say("look").await;
    let question = room.asked(&id).await;
    room.answer(&id, &question, true, true).await;
    room.ended(&id).await;
    assert!(room.left_ms().await.is_some());

    room.engine.end_trust(&room.conversation).await;
    assert_eq!(room.left_ms().await, None);
    let id = room.say("look").await;
    room.asked(&id).await;
}

#[tokio::test(start_paused = true)]
async fn taking_it_back_counts_even_while_the_reviewer_thinks() {
    let mut room = room(Some(Verdict::Allow), LATE, true).await;
    room.trust().await;
    let id = room.say("look").await;
    room.until(&id, |turn| turn.status == TurnStatus::Reviewing)
        .await;
    room.engine.end_trust(&room.conversation).await;
    room.asked(&id).await;
    assert_eq!(room.ran(), 1);
}

#[tokio::test(start_paused = true)]
async fn it_holds_for_one_conversation_and_not_for_other_devices() {
    let mut room = room(Some(Verdict::Allow), SOON, true).await;
    room.trust().await;
    let id = room.say_from("look", Origin::Device).await;
    let question = room.asked(&id).await;
    assert!(!question.may_last);
    room.answer(&id, &question, false, false).await;
    room.ended(&id).await;

    room.conversation = room.engine.create_conversation().await.unwrap().id;
    assert_eq!(room.left_ms().await, None);
    let id = room.say("look").await;
    room.asked(&id).await;
}

#[tokio::test(start_paused = true)]
async fn the_reviewer_reads_the_users_words_and_nothing_else() {
    let mut room = room(Some(Verdict::Allow), SOON, true).await;
    for text in ["hello", "look"] {
        let id = room.say(text).await;
        if text == "look" {
            let question = room.asked(&id).await;
            room.answer(&id, &question, true, false).await;
        }
        room.ended(&id).await;
    }
    let seen = room.judge.seen.lock().unwrap();
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].said, ["hello", "look"]);
}

#[tokio::test(start_paused = true)]
async fn a_request_without_a_reason_goes_back_to_the_model() {
    let mut room = room(Some(Verdict::Allow), SOON, true).await;
    let id = room.say("vague").await;
    let done = room.ended(&id).await;
    assert_eq!(done.reply_text, "got error: say why");
    assert!(room.judge.seen.lock().unwrap().is_empty());
}

#[tokio::test(start_paused = true)]
async fn stopping_ends_a_review_too() {
    let mut room = room(Some(Verdict::Allow), LATE, true).await;
    room.trust().await;
    let id = room.say("look").await;
    room.until(&id, |turn| turn.status == TurnStatus::Reviewing)
        .await;
    room.engine.cancel_turn(&id).await.unwrap();
    assert_eq!(room.ended(&id).await.status, TurnStatus::Cancelled);
    assert_eq!(room.ran(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_yes_to_what_the_reviewer_refuses_does_not_last() {
    let mut room = room(Some(Verdict::Deny), LATE, true).await;
    let id = room.say("look").await;
    let question = room.asked(&id).await;
    room.answer(&id, &question, true, true).await;
    room.ended(&id).await;
    assert_eq!((room.ran(), room.left_ms().await), (0, None));
}

#[tokio::test(start_paused = true)]
async fn an_old_answer_never_reaches_a_new_question() {
    let mut room = room(Some(Verdict::Allow), SOON, true).await;
    let id = room.say("look").await;
    let first = room.asked(&id).await;
    room.answer(&id, &first, false, false).await;
    room.ended(&id).await;
    let id = room.say("look").await;
    let second = room.asked(&id).await;
    assert_ne!(first.call.call_id, second.call.call_id);
    assert_eq!(second.call.arguments["folder"], "/code", "always shown");
    room.answer(&id, &first, true, false).await;
    tokio::time::sleep(LATE).await;
    assert_eq!(room.ran(), 0);
}
