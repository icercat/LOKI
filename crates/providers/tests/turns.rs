//! The turn pipeline, driven by the scripted model on a paused clock.

use std::sync::Arc;

use loki_core::{
    Engine, EngineError, EngineSettings, Event, Memories, Origin, Parts, Reply, StoreError, new_id,
    slots::{Embedder, Permission, Tool, ToolError, ToolOutput, ToolSpec},
    store::{NewTurn, fail_unfinished},
};
use loki_protocol::{ErrorKind, Stage, StepDetail, ToolOutcome, TurnStatus, TurnView};
use loki_providers::{HeuristicCounter, Lexical, RecentMessages, Scripted, ScriptedConfig};
use loki_stores::Sqlite;
use tokio::sync::broadcast::Receiver;

const SCRIPT: &str = r#"
[[reply]]
match = "slow"
text = "0123456789012345678901234567890123456789"
delta_ms = 500

[[reply]]
match = "cut"
text = "half a rep"
fail = "interrupted"

[[reply]]
match = "down"
text = ""
fail = "unreachable"

[[reply]]
match = "think"
reasoning = "deep"
text = "done"

[[reply]]
match = "blank"
text = ""

[[reply]]
match = "use echo"
text = "no tools"
tool = { name = "echo", arguments = { say = "a \"{message}\"" }, then = "got {result}" }

[[reply]]
match = "misuse"
text = "no tools"
tool = { name = "echo", then = "got {result}" }

[[reply]]
match = "ask me"
text = "no tools"
tool = { name = "ask_first", arguments = { say = "yes" }, then = "got {result}" }

[[reply]]
text = "echo {message} after {previous} 🙂"
"#;

/// Echoes its argument, or refuses, as asked.
struct Echo {
    asks: bool,
}

#[async_trait::async_trait]
impl Tool for Echo {
    fn spec(&self) -> Option<ToolSpec> {
        Some(ToolSpec {
            name: if self.asks { "ask_first" } else { "echo" }.into(),
            description: "test".into(),
            parameters: serde_json::json!({"type": "object"}),
        })
    }

    fn permission(&self, _: &serde_json::Value) -> Result<Permission, ToolError> {
        Ok(if self.asks {
            Permission::User
        } else {
            Permission::Free
        })
    }

    async fn call(&self, arguments: serde_json::Value) -> Result<ToolOutput, ToolError> {
        match arguments["say"].as_str() {
            Some(text) => Ok(ToolOutput {
                text: text.into(),
                play: Some("happy".into()),
            }),
            None => Err(ToolError("say something".into())),
        }
    }
}

fn engine_on(store: Sqlite, context: &str) -> Engine {
    engine_with(store, context, None)
}

fn engine_with(store: Sqlite, context: &str, embedder: Option<Arc<dyn Embedder>>) -> Engine {
    let store: Arc<dyn loki_core::Store> = Arc::new(store);
    let config: ScriptedConfig = toml::from_str(context).unwrap();
    Engine::new(
        Parts {
            memories: embedder
                .map(|embedder| Arc::new(Memories::new(Arc::clone(&store), embedder, 6))),
            store,
            model: Arc::new(Scripted::from_script(config, SCRIPT).unwrap()),
            context: Arc::new(RecentMessages::new(Box::new(HeuristicCounter))),
            tools: vec![
                Arc::new(Echo { asks: false }),
                Arc::new(Echo { asks: true }),
            ],
            guard: None,
            dreamer: None,
        },
        EngineSettings {
            system_prompt: "You are Loki.".into(),
            components: false,
        },
    )
}

async fn engine() -> (Engine, String) {
    let engine = engine_on(Sqlite::in_memory().unwrap(), "");
    let conversation = engine.create_conversation().await.unwrap();
    (engine, conversation.id)
}

#[tokio::test]
async fn the_model_hears_about_components_only_when_the_app_can_draw_them() {
    for components in [true, false] {
        let store: Arc<dyn loki_core::Store> = Arc::new(Sqlite::in_memory().unwrap());
        let config: ScriptedConfig = toml::from_str("").unwrap();
        let engine = Engine::new(
            Parts {
                store,
                model: Arc::new(Scripted::from_script(config, SCRIPT).unwrap()),
                context: Arc::new(RecentMessages::new(Box::new(HeuristicCounter))),
                tools: Vec::new(),
                memories: None,
                guard: None,
                dreamer: None,
            },
            EngineSettings {
                system_prompt: "You are Loki.".into(),
                components,
            },
        );
        let conversation = engine.create_conversation().await.unwrap();
        let mut events = engine.subscribe();
        let turn = say(&engine, &conversation.id, "hello").await;
        until(&mut events, &turn.id, |status| {
            status == TurnStatus::Completed
        })
        .await;
        let steps = engine.store().trace(&turn.id).await.unwrap();
        let sent = serde_json::to_string(&steps).unwrap();
        assert_eq!(sent.contains("```ui"), components);
    }
}

async fn say(engine: &Engine, conversation: &str, text: &str) -> TurnView {
    engine
        .start_turn(
            &NewTurn {
                turn_id: &new_id(),
                conversation_id: conversation,
                text,
                device: "test",
            },
            Origin::Host,
        )
        .await
        .unwrap()
}

async fn until(events: &mut Receiver<Event>, id: &str, wanted: fn(TurnStatus) -> bool) -> TurnView {
    loop {
        if let Event::TurnStatus(turn) = events.recv().await.unwrap()
            && turn.id == id
            && wanted(turn.status)
        {
            return turn;
        }
    }
}

async fn ask(engine: &Engine, conversation: &str, text: &str) -> TurnView {
    let mut events = engine.subscribe();
    let turn = say(engine, conversation, text).await;
    until(&mut events, &turn.id, TurnStatus::is_terminal).await
}

async fn steps(engine: &Engine, turn: &str) -> Vec<StepDetail> {
    let steps = engine.store().trace(turn).await.unwrap();
    assert!(steps.iter().enumerate().all(|(i, s)| s.seq as usize == i));
    steps.into_iter().map(|step| step.detail).collect()
}

#[tokio::test(start_paused = true)]
async fn a_reply_streams_is_saved_and_leaves_a_full_trace() {
    let (engine, conversation) = engine().await;
    let mut events = engine.subscribe();
    let turn = say(&engine, &conversation, "hi").await;

    let mut streamed = String::new();
    let done = loop {
        match events.recv().await.unwrap() {
            Event::Delta { offset, text, .. } => {
                assert_eq!(offset as usize, streamed.encode_utf16().count());
                streamed.push_str(&text);
            }
            Event::TurnStatus(turn) if turn.status.is_terminal() => break turn,
            _ => {}
        }
    };
    assert_eq!(done.status, TurnStatus::Completed);
    assert_eq!(streamed, "echo hi after … 🙂");
    assert_eq!(done.reply_text, streamed);
    assert!(done.usage.is_some() && done.finished_at.is_some());

    let steps = steps(&engine, &turn.id).await;
    assert!(matches!(steps[0], StepDetail::Received { .. }));
    assert!(matches!(
        steps[1],
        StepDetail::ContextBuilt { included: 0, .. }
    ));
    let StepDetail::ModelCalled { body, .. } = &steps[2] else {
        panic!("{steps:?}")
    };
    let system = body["messages"][0]["content"].as_str().unwrap();
    assert!(
        system.starts_with("You are Loki.\n\nToday is 2"),
        "{system}"
    );
    assert!(matches!(
        steps[3],
        StepDetail::FirstToken { reasoning: false }
    ));
    assert!(matches!(&steps[4], StepDetail::Completed { reply, .. } if *reply == streamed));
    assert_eq!(
        engine
            .store()
            .conversation(&conversation)
            .await
            .unwrap()
            .title,
        "hi"
    );
}

#[tokio::test(start_paused = true)]
async fn later_turns_remember_earlier_ones() {
    let (engine, conversation) = engine().await;
    ask(&engine, &conversation, "first").await;
    let second = ask(&engine, &conversation, "second").await;
    assert_eq!(second.reply_text, "echo second after first 🙂");
}

#[tokio::test(start_paused = true)]
async fn queued_messages_run_in_order_and_never_leak_forward() {
    let (engine, conversation) = engine().await;
    let mut events = engine.subscribe();
    let first = say(&engine, &conversation, "slow one").await;
    let second = say(&engine, &conversation, "two").await;
    let third = say(&engine, &conversation, "three").await;
    let first = until(&mut events, &first.id, TurnStatus::is_terminal).await;
    let third = until(&mut events, &third.id, TurnStatus::is_terminal).await;

    assert!(first.finished_at <= third.finished_at);
    assert_eq!(third.reply_text, "echo three after two 🙂");
    let StepDetail::ModelCalled { body, .. } = &steps(&engine, &first.id).await[2] else {
        panic!()
    };
    assert_eq!(body["messages"].as_array().unwrap().len(), 2);
    let StepDetail::ModelCalled { body, .. } = &steps(&engine, &second.id).await[2] else {
        panic!()
    };
    let contents: Vec<_> = body["messages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["role"].as_str().unwrap())
        .collect();
    assert_eq!(contents, ["system", "user", "assistant", "user"]);
}

#[tokio::test(start_paused = true)]
async fn stopping_keeps_the_partial_reply_out_of_later_prompts() {
    let (engine, conversation) = engine().await;
    let mut events = engine.subscribe();
    let turn = say(&engine, &conversation, "slow").await;
    while !matches!(events.recv().await.unwrap(), Event::Delta { offset: 6, .. }) {}
    // The live text is visible to whoever opens the conversation now.
    let turns = engine.snapshot(&conversation).await.unwrap().turns;
    assert_eq!(turns[0].reply_text, "01234567");

    engine.cancel_turn(&turn.id).await.unwrap();
    let stopped = until(&mut events, &turn.id, TurnStatus::is_terminal).await;
    assert_eq!(stopped.status, TurnStatus::Cancelled);
    assert_eq!(stopped.reply_text, "01234567");
    assert!(matches!(
        steps(&engine, &turn.id).await.last(),
        Some(StepDetail::Cancelled {
            stage: Stage::Stream,
            ..
        })
    ));
    engine.cancel_turn(&turn.id).await.unwrap();

    let next = ask(&engine, &conversation, "next").await;
    let StepDetail::ModelCalled { body, .. } = &steps(&engine, &next.id).await[2] else {
        panic!()
    };
    assert!(!body.to_string().contains("01234567"));
    assert!(body.to_string().contains("slow"));
}

#[tokio::test(start_paused = true)]
async fn a_queued_turn_can_be_stopped_before_it_starts() {
    let (engine, conversation) = engine().await;
    let mut events = engine.subscribe();
    let first = say(&engine, &conversation, "slow").await;
    let second = say(&engine, &conversation, "never").await;
    tokio::task::yield_now().await;
    engine.cancel_turn(&second.id).await.unwrap();
    until(&mut events, &first.id, TurnStatus::is_terminal).await;
    tokio::time::sleep(std::time::Duration::from_secs(5)).await;
    let second = engine.store().turn(&second.id).await.unwrap();
    assert_eq!(second.status, TurnStatus::Cancelled);
    assert_eq!(steps(&engine, &second.id).await.len(), 2);
}

#[tokio::test(start_paused = true)]
async fn failures_say_where_and_why() {
    for (text, kind, stage, reply) in [
        ("down", ErrorKind::Unreachable, Stage::Model, ""),
        ("cut", ErrorKind::Interrupted, Stage::Stream, "half a rep"),
        ("blank", ErrorKind::InvalidResponse, Stage::Model, ""),
    ] {
        let (engine, conversation) = engine().await;
        let turn = ask(&engine, &conversation, text).await;
        assert_eq!(turn.status, TurnStatus::Failed);
        assert_eq!(turn.reply_text, reply);
        if text == "blank" {
            let usage = turn
                .usage
                .expect("usage supplied with the empty completion");
            assert!(usage.prompt_tokens > 0);
            assert_eq!(usage.output_tokens, 0);
        } else {
            assert!(
                turn.usage.is_none(),
                "do not invent usage on transport failure"
            );
        }
        let error = turn.error.unwrap();
        assert_eq!((error.kind, error.stage), (kind, stage), "{text}");
        let steps = steps(&engine, &turn.id).await;
        assert!(
            steps
                .iter()
                .any(|s| matches!(s, StepDetail::ModelCalled { .. }))
        );
        assert!(matches!(steps.last(), Some(StepDetail::Failed { .. })));
    }
}

#[tokio::test(start_paused = true)]
async fn a_message_too_long_for_the_model_is_refused_not_cut() {
    let engine = engine_on(
        Sqlite::in_memory().unwrap(),
        "context_tokens = 100\nmax_output_tokens = 20",
    );
    let conversation = engine.create_conversation().await.unwrap().id;
    let turn = ask(&engine, &conversation, &"字".repeat(80)).await;
    assert_eq!(turn.error.unwrap().kind, ErrorKind::MessageTooLong);
}

#[tokio::test(start_paused = true)]
async fn thinking_stays_in_the_trace() {
    let (engine, conversation) = engine().await;
    let turn = ask(&engine, &conversation, "think").await;
    assert_eq!(turn.reply_text, "done");
    let steps = steps(&engine, &turn.id).await;
    assert!(steps.contains(&StepDetail::FirstToken { reasoning: true }));
    assert!(
        matches!(steps.last(), Some(StepDetail::Completed { reasoning, .. }) if reasoning == "deep")
    );
}

#[tokio::test(start_paused = true)]
async fn retry_is_a_second_attempt_at_the_same_message() {
    let (engine, conversation) = engine().await;
    let failed = ask(&engine, &conversation, "cut").await;
    let mut events = engine.subscribe();
    let retry = engine
        .retry_turn(&new_id(), &failed.id, "test", Origin::Host)
        .await
        .unwrap();
    assert_eq!((retry.position, retry.attempt), (failed.position, 2));
    assert_eq!(retry.user_text, "cut");
    until(&mut events, &retry.id, TurnStatus::is_terminal).await;

    // The older attempt can no longer be retried, and neither can anything
    // once the conversation has moved on.
    let refused = engine
        .retry_turn(&new_id(), &failed.id, "test", Origin::Host)
        .await;
    assert!(matches!(
        refused,
        Err(EngineError::Store(StoreError::NotRetryable))
    ));
    ask(&engine, &conversation, "fine").await;
    let refused = engine
        .retry_turn(&new_id(), &retry.id, "test", Origin::Host)
        .await;
    assert!(matches!(
        refused,
        Err(EngineError::Store(StoreError::NotRetryable))
    ));
}

#[tokio::test(start_paused = true)]
async fn sending_the_same_turn_twice_is_harmless() {
    let (engine, conversation) = engine().await;
    let turn = ask(&engine, &conversation, "once").await;
    let again = engine
        .start_turn(
            &NewTurn {
                turn_id: &turn.id,
                conversation_id: &conversation,
                text: "once",
                device: "test",
            },
            Origin::Host,
        )
        .await
        .unwrap();
    assert_eq!(again, turn);
    assert_eq!(engine.store().turns(&conversation).await.unwrap().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn deleting_a_conversation_mid_reply_removes_everything() {
    let (engine, conversation) = engine().await;
    let mut events = engine.subscribe();
    let turn = say(&engine, &conversation, "slow").await;
    while !matches!(events.recv().await.unwrap(), Event::Delta { .. }) {}
    engine.delete_conversation(&conversation).await.unwrap();
    tokio::time::sleep(std::time::Duration::from_secs(60)).await;
    assert!(engine.store().trace(&turn.id).await.unwrap().is_empty());
    assert!(engine.store().conversations().await.unwrap().is_empty());
    // The engine still works.
    let next = engine.create_conversation().await.unwrap().id;
    assert_eq!(
        ask(&engine, &next, "hi").await.status,
        TurnStatus::Completed
    );
}

#[tokio::test(start_paused = true)]
async fn a_crash_keeps_the_text_and_marks_the_turn() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("loki.db");
    let engine = engine_on(Sqlite::open(&path).unwrap(), "");
    let conversation = engine.create_conversation().await.unwrap().id;
    let mut events = engine.subscribe();
    let turn = say(&engine, &conversation, "slow").await;
    while !matches!(
        events.recv().await.unwrap(),
        Event::Delta { offset: 20, .. }
    ) {}

    // A second store on the same file sees what a restart would.
    let restarted = engine_on(Sqlite::open(&path).unwrap(), "");
    assert_eq!(fail_unfinished(restarted.store()).await.unwrap(), 1);
    let turn = restarted.store().turn(&turn.id).await.unwrap();
    assert_eq!(turn.error.unwrap().kind, ErrorKind::HostStopped);
    assert!(turn.reply_text.starts_with("0123456789"));
    assert_eq!(fail_unfinished(restarted.store()).await.unwrap(), 0);
}

#[tokio::test(start_paused = true)]
async fn shutting_down_leaves_no_worker_behind() {
    let (engine, conversation) = engine().await;
    let mut events = engine.subscribe();
    let first = say(&engine, &conversation, "slow").await;
    let second = say(&engine, &conversation, "hi").await;
    until(&mut events, &first.id, |s| s == TurnStatus::Streaming).await;

    engine.shut_down().await;
    tokio::time::sleep(std::time::Duration::from_secs(60)).await;
    let store = engine.store();
    let status = async |id: &str| store.turn(id).await.unwrap().status;
    assert_eq!(status(&first.id).await, TurnStatus::Cancelled);
    assert_eq!(
        status(&second.id).await,
        TurnStatus::Queued,
        "left for the next host"
    );
    let late = say(&engine, &conversation, "late").await;
    tokio::time::sleep(std::time::Duration::from_secs(60)).await;
    assert_eq!(status(&late.id).await, TurnStatus::Queued);
}

#[tokio::test(start_paused = true)]
async fn a_turn_left_behind_can_still_be_stopped() {
    let (engine, conversation) = engine().await;
    let mut events = engine.subscribe();
    let turn = say(&engine, &conversation, "hi").await;
    until(&mut events, &turn.id, TurnStatus::is_terminal).await;
    // As if the final write had failed.
    engine
        .store()
        .set_status(&turn.id, TurnStatus::Streaming)
        .await
        .unwrap();
    engine.cancel_turn(&turn.id).await.unwrap();
    assert_eq!(
        engine.store().turn(&turn.id).await.unwrap().status,
        TurnStatus::Cancelled
    );
}

#[tokio::test(start_paused = true)]
async fn a_tool_runs_and_its_answer_reaches_the_model() {
    let (engine, conversation) = engine().await;
    let mut events = engine.subscribe();
    let turn = say(&engine, &conversation, "use echo").await;
    let mut played = None;
    let done = loop {
        match events.recv().await.unwrap() {
            Event::AvatarPlay(action) => played = Some(action),
            Event::TurnStatus(turn) if turn.status.is_terminal() => break turn,
            _ => {}
        }
    };
    assert_eq!(done.reply_text, "got a \"use echo\"");
    assert_eq!(played.as_deref(), Some("happy"));

    let steps = steps(&engine, &turn.id).await;
    let calls = steps
        .iter()
        .filter_map(|step| match step {
            StepDetail::ModelCalled { body, .. } => Some(body),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(calls.len(), 2);
    assert_eq!(calls[0]["tools"][0]["function"]["name"], "echo");
    let messages = calls[1]["messages"].as_array().unwrap();
    let [.., asked, answered] = messages.as_slice() else {
        panic!("{messages:?}")
    };
    assert_eq!(asked["tool_calls"][0]["id"], answered["tool_call_id"]);
    assert_eq!(answered["role"], "tool");
    assert!(steps.iter().any(|step| matches!(
        step,
        StepDetail::ToolFinished {
            outcome: ToolOutcome::Done,
            ..
        }
    )));
}

#[tokio::test(start_paused = true)]
async fn a_failing_tool_is_explained_to_the_model_and_the_turn_goes_on() {
    let (engine, conversation) = engine().await;
    let done = ask(&engine, &conversation, "misuse").await;
    assert_eq!(done.status, TurnStatus::Completed);
    assert_eq!(done.reply_text, "got error: say something");
}

#[tokio::test(start_paused = true)]
async fn a_tool_that_needs_a_yes_waits_for_it() {
    for (allow, reply) in [
        (true, "got yes"),
        (false, "got the user did not allow this"),
    ] {
        let (engine, conversation) = engine().await;
        let mut events = engine.subscribe();
        let turn = say(&engine, &conversation, "ask me").await;
        let waiting = until(&mut events, &turn.id, |s| s == TurnStatus::AwaitingApproval).await;
        let pending = waiting.pending.unwrap();
        assert_eq!(pending.call.arguments["say"], "yes");
        assert!(!pending.may_last);

        // Someone who opens the conversation now is asked too.
        let turns = engine.snapshot(&conversation).await.unwrap().turns;
        assert_eq!(turns[0].pending.as_ref(), Some(&pending));

        let say = |allow| Reply {
            allow,
            lasting: false,
            device: "test".into(),
            picture: None,
        };
        engine
            .answer_tool(&turn.id, "another call", say(true))
            .await;
        engine
            .answer_tool(&turn.id, &pending.call.call_id, say(allow))
            .await;
        let done = until(&mut events, &turn.id, TurnStatus::is_terminal).await;
        assert_eq!(done.reply_text, reply);
        assert_eq!(done.pending, None);
    }
}

#[tokio::test(start_paused = true)]
async fn stopping_ends_the_wait_for_an_answer() {
    let (engine, conversation) = engine().await;
    let mut events = engine.subscribe();
    let turn = say(&engine, &conversation, "ask me").await;
    until(&mut events, &turn.id, |s| s == TurnStatus::AwaitingApproval).await;
    engine.cancel_turn(&turn.id).await.unwrap();
    let done = until(&mut events, &turn.id, TurnStatus::is_terminal).await;
    assert_eq!(done.status, TurnStatus::Cancelled);
}

#[tokio::test]
async fn another_conversation_remembers_until_the_first_is_deleted() {
    let engine = engine_with(Sqlite::in_memory().unwrap(), "", Some(Arc::new(Lexical)));
    let first = engine.create_conversation().await.unwrap().id;
    ask(&engine, &first, "我的貓叫麻糬").await;
    let memories = engine.memories().unwrap();
    memories.catch_up().await.unwrap();
    memories.remember("使用者住在台南").await.unwrap();
    let (facts, exchanges) = memories.list().await.unwrap();
    assert_eq!((facts.len(), exchanges), (1, 1));

    let second = engine.create_conversation().await.unwrap().id;
    let turn = ask(&engine, &second, "麻糬是我的貓嗎").await;
    let steps = steps(&engine, &turn.id).await;
    let recalled = steps
        .iter()
        .find_map(|step| match step {
            StepDetail::MemoryRecalled { items, .. } => Some(items),
            _ => None,
        })
        .expect("something recalled");
    // What Loki was asked to keep comes first, though it does not match.
    assert_eq!(
        (recalled[0].text.as_str(), recalled[0].score),
        ("使用者住在台南", 0.0)
    );
    assert!(recalled[1].text.contains("我的貓叫麻糬") && recalled[1].score > 0.0);
    let prompt = steps
        .iter()
        .find_map(|step| match step {
            StepDetail::ModelCalled { body, .. } => Some(body.to_string()),
            _ => None,
        })
        .unwrap();
    assert!(prompt.contains("我的貓叫麻糬") && prompt.contains("台南"));

    engine.delete_conversation(&first).await.unwrap();
    engine.delete_conversation(&second).await.unwrap();
    assert!(memories.recall("麻糬").await.unwrap().is_empty());
    assert_eq!(memories.list().await.unwrap().0.len(), 1, "facts stay");
}

#[tokio::test]
async fn opting_out_hides_indexed_remarks_and_stops_new_writes_until_opt_in() {
    let engine = engine_with(Sqlite::in_memory().unwrap(), "", Some(Arc::new(Lexical)));
    let memories = engine.memories().unwrap();
    let first = engine
        .append_remark("remark-a", "desk", "穿山甲爬上樹")
        .await
        .unwrap();
    memories.catch_up().await.unwrap();
    assert!(engine.store().memories().await.unwrap().is_empty());
    memories.set_remember_remarks(true).await;
    memories.catch_up().await.unwrap();
    let found = memories.bring_up("穿山甲爬上樹").await.unwrap();
    assert_eq!(found.len(), 1);
    assert!(found[0].text.contains("未經使用者確認"));
    assert_eq!(memories.list().await.unwrap().1, 1);

    memories.set_remember_remarks(false).await;
    engine
        .append_remark("remark-b", "desk", "熊貓吃竹子")
        .await
        .unwrap();
    memories.catch_up().await.unwrap();
    memories.refresh().await.unwrap();
    assert!(memories.recall("穿山甲爬上樹").await.unwrap().is_empty());
    assert_eq!(memories.list().await.unwrap().1, 0);
    assert_eq!(engine.store().memories().await.unwrap().len(), 1);
    assert_eq!(
        engine
            .store()
            .turns(&first.conversation_id)
            .await
            .unwrap()
            .len(),
        2
    );

    memories.set_remember_remarks(true).await;
    memories.catch_up().await.unwrap();
    assert_eq!(memories.list().await.unwrap().1, 2);
    engine
        .delete_conversation(&first.conversation_id)
        .await
        .unwrap();
    assert!(memories.recall("穿山甲爬上樹").await.unwrap().is_empty());
    assert!(engine.store().memories().await.unwrap().is_empty());
}
