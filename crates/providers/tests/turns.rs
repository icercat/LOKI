//! The turn pipeline, driven by the scripted model on a paused clock.

use std::sync::Arc;

use loki_core::{
    Engine, EngineError, EngineSettings, Event, Store, StoreError, new_id, store::NewTurn,
};
use loki_protocol::{ErrorKind, Stage, StepDetail, TurnStatus, TurnView};
use loki_providers::{HeuristicCounter, RecentMessages, Scripted, ScriptedConfig};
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
text = "echo {message} after {previous} 🙂"
"#;

fn engine_on(store: Store, context: &str) -> Engine {
    let config: ScriptedConfig = toml::from_str(context).unwrap();
    Engine::new(
        Arc::new(store),
        Arc::new(Scripted::from_script(config, SCRIPT).unwrap()),
        Arc::new(RecentMessages::new(Box::new(HeuristicCounter))),
        EngineSettings {
            system_prompt: "You are Loki.".into(),
        },
    )
}

fn engine() -> (Engine, String) {
    let engine = engine_on(Store::in_memory().unwrap(), "");
    let conversation = engine.create_conversation().unwrap();
    (engine, conversation.id)
}

fn say(engine: &Engine, conversation: &str, text: &str) -> TurnView {
    engine
        .start_turn(&NewTurn {
            turn_id: &new_id(),
            conversation_id: conversation,
            text,
            device: "test",
        })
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
    let turn = say(engine, conversation, text);
    until(&mut events, &turn.id, TurnStatus::is_terminal).await
}

fn steps(engine: &Engine, turn: &str) -> Vec<StepDetail> {
    let steps = engine.store().trace(turn).unwrap();
    assert!(steps.iter().enumerate().all(|(i, s)| s.seq as usize == i));
    steps.into_iter().map(|step| step.detail).collect()
}

#[tokio::test(start_paused = true)]
async fn a_reply_streams_is_saved_and_leaves_a_full_trace() {
    let (engine, conversation) = engine();
    let mut events = engine.subscribe();
    let turn = say(&engine, &conversation, "hi");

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

    let steps = steps(&engine, &turn.id);
    assert!(matches!(steps[0], StepDetail::Received { .. }));
    assert!(matches!(
        steps[1],
        StepDetail::ContextBuilt { included: 0, .. }
    ));
    let StepDetail::ModelCalled { body, .. } = &steps[2] else {
        panic!("{steps:?}")
    };
    assert_eq!(body["messages"][0]["content"], "You are Loki.");
    assert!(matches!(
        steps[3],
        StepDetail::FirstToken { reasoning: false }
    ));
    assert!(matches!(&steps[4], StepDetail::Completed { reply, .. } if *reply == streamed));
    assert_eq!(
        engine.store().conversation(&conversation).unwrap().title,
        "hi"
    );
}

#[tokio::test(start_paused = true)]
async fn later_turns_remember_earlier_ones() {
    let (engine, conversation) = engine();
    ask(&engine, &conversation, "first").await;
    let second = ask(&engine, &conversation, "second").await;
    assert_eq!(second.reply_text, "echo second after first 🙂");
}

#[tokio::test(start_paused = true)]
async fn queued_messages_run_in_order_and_never_leak_forward() {
    let (engine, conversation) = engine();
    let mut events = engine.subscribe();
    let first = say(&engine, &conversation, "slow one");
    let second = say(&engine, &conversation, "two");
    let third = say(&engine, &conversation, "three");
    let first = until(&mut events, &first.id, TurnStatus::is_terminal).await;
    let third = until(&mut events, &third.id, TurnStatus::is_terminal).await;

    assert!(first.finished_at <= third.finished_at);
    assert_eq!(third.reply_text, "echo three after two 🙂");
    let StepDetail::ModelCalled { body, .. } = &steps(&engine, &first.id)[2] else {
        panic!()
    };
    assert_eq!(body["messages"].as_array().unwrap().len(), 2);
    let StepDetail::ModelCalled { body, .. } = &steps(&engine, &second.id)[2] else {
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
    let (engine, conversation) = engine();
    let mut events = engine.subscribe();
    let turn = say(&engine, &conversation, "slow");
    while !matches!(events.recv().await.unwrap(), Event::Delta { offset: 6, .. }) {}
    // The live text is visible to whoever opens the conversation now.
    let (_, turns) = engine.snapshot(&conversation).unwrap();
    assert_eq!(turns[0].reply_text, "01234567");

    engine.cancel_turn(&turn.id).unwrap();
    let stopped = until(&mut events, &turn.id, TurnStatus::is_terminal).await;
    assert_eq!(stopped.status, TurnStatus::Cancelled);
    assert_eq!(stopped.reply_text, "01234567");
    assert!(matches!(
        steps(&engine, &turn.id).last(),
        Some(StepDetail::Cancelled {
            stage: Stage::Stream,
            ..
        })
    ));
    engine.cancel_turn(&turn.id).unwrap();

    let next = ask(&engine, &conversation, "next").await;
    let StepDetail::ModelCalled { body, .. } = &steps(&engine, &next.id)[2] else {
        panic!()
    };
    assert!(!body.to_string().contains("01234567"));
    assert!(body.to_string().contains("slow"));
}

#[tokio::test(start_paused = true)]
async fn a_queued_turn_can_be_stopped_before_it_starts() {
    let (engine, conversation) = engine();
    let mut events = engine.subscribe();
    let first = say(&engine, &conversation, "slow");
    let second = say(&engine, &conversation, "never");
    tokio::task::yield_now().await;
    engine.cancel_turn(&second.id).unwrap();
    until(&mut events, &first.id, TurnStatus::is_terminal).await;
    tokio::time::sleep(std::time::Duration::from_secs(5)).await;
    let second = engine.store().turn(&second.id).unwrap();
    assert_eq!(second.status, TurnStatus::Cancelled);
    assert_eq!(steps(&engine, &second.id).len(), 2);
}

#[tokio::test(start_paused = true)]
async fn failures_say_where_and_why() {
    for (text, kind, stage, reply) in [
        ("down", ErrorKind::Unreachable, Stage::Model, ""),
        ("cut", ErrorKind::Interrupted, Stage::Stream, "half a rep"),
        ("blank", ErrorKind::InvalidResponse, Stage::Model, ""),
    ] {
        let (engine, conversation) = engine();
        let turn = ask(&engine, &conversation, text).await;
        assert_eq!(turn.status, TurnStatus::Failed);
        assert_eq!(turn.reply_text, reply);
        let error = turn.error.unwrap();
        assert_eq!((error.kind, error.stage), (kind, stage), "{text}");
        let steps = steps(&engine, &turn.id);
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
        Store::in_memory().unwrap(),
        "context_tokens = 100\nmax_output_tokens = 20",
    );
    let conversation = engine.create_conversation().unwrap().id;
    let turn = ask(&engine, &conversation, &"字".repeat(80)).await;
    assert_eq!(turn.error.unwrap().kind, ErrorKind::MessageTooLong);
}

#[tokio::test(start_paused = true)]
async fn thinking_stays_in_the_trace() {
    let (engine, conversation) = engine();
    let turn = ask(&engine, &conversation, "think").await;
    assert_eq!(turn.reply_text, "done");
    let steps = steps(&engine, &turn.id);
    assert!(steps.contains(&StepDetail::FirstToken { reasoning: true }));
    assert!(
        matches!(steps.last(), Some(StepDetail::Completed { reasoning, .. }) if reasoning == "deep")
    );
}

#[tokio::test(start_paused = true)]
async fn retry_is_a_second_attempt_at_the_same_message() {
    let (engine, conversation) = engine();
    let failed = ask(&engine, &conversation, "cut").await;
    let mut events = engine.subscribe();
    let retry = engine.retry_turn(&new_id(), &failed.id, "test").unwrap();
    assert_eq!((retry.position, retry.attempt), (failed.position, 2));
    assert_eq!(retry.user_text, "cut");
    until(&mut events, &retry.id, TurnStatus::is_terminal).await;

    // The older attempt can no longer be retried, and neither can anything
    // once the conversation has moved on.
    let refused = engine.retry_turn(&new_id(), &failed.id, "test");
    assert!(matches!(
        refused,
        Err(EngineError::Store(StoreError::NotRetryable))
    ));
    ask(&engine, &conversation, "fine").await;
    let refused = engine.retry_turn(&new_id(), &retry.id, "test");
    assert!(matches!(
        refused,
        Err(EngineError::Store(StoreError::NotRetryable))
    ));
}

#[tokio::test(start_paused = true)]
async fn sending_the_same_turn_twice_is_harmless() {
    let (engine, conversation) = engine();
    let turn = ask(&engine, &conversation, "once").await;
    let again = engine
        .start_turn(&NewTurn {
            turn_id: &turn.id,
            conversation_id: &conversation,
            text: "once",
            device: "test",
        })
        .unwrap();
    assert_eq!(again, turn);
    assert_eq!(engine.store().turns(&conversation).unwrap().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn deleting_a_conversation_mid_reply_removes_everything() {
    let (engine, conversation) = engine();
    let mut events = engine.subscribe();
    let turn = say(&engine, &conversation, "slow");
    while !matches!(events.recv().await.unwrap(), Event::Delta { .. }) {}
    engine.delete_conversation(&conversation).unwrap();
    tokio::time::sleep(std::time::Duration::from_secs(60)).await;
    assert!(engine.store().trace(&turn.id).unwrap().is_empty());
    assert!(engine.store().conversations().unwrap().is_empty());
    // The engine still works.
    let next = engine.create_conversation().unwrap().id;
    assert_eq!(
        ask(&engine, &next, "hi").await.status,
        TurnStatus::Completed
    );
}

#[tokio::test(start_paused = true)]
async fn a_crash_keeps_the_text_and_marks_the_turn() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("loki.db");
    let engine = engine_on(Store::open(&path).unwrap(), "");
    let conversation = engine.create_conversation().unwrap().id;
    let mut events = engine.subscribe();
    let turn = say(&engine, &conversation, "slow");
    while !matches!(
        events.recv().await.unwrap(),
        Event::Delta { offset: 20, .. }
    ) {}

    // A second store on the same file sees what a restart would.
    let restarted = engine_on(Store::open(&path).unwrap(), "");
    assert_eq!(restarted.store().fail_unfinished().unwrap(), 1);
    let turn = restarted.store().turn(&turn.id).unwrap();
    assert_eq!(turn.error.unwrap().kind, ErrorKind::HostStopped);
    assert!(turn.reply_text.starts_with("0123456789"));
    assert_eq!(restarted.store().fail_unfinished().unwrap(), 0);
}

#[test]
fn devices_are_known_by_a_hash_and_can_be_revoked() {
    let store = Store::in_memory().unwrap();
    let (device, token) = store.add_device("laptop").unwrap();
    assert_eq!(store.authenticate(&token).unwrap().unwrap().id, device.id);
    assert!(store.authenticate("loki_wrong").unwrap().is_none());
    store.revoke_device(&device.id).unwrap();
    assert!(store.authenticate(&token).unwrap().is_none());
    assert!(!store.device_is_active(&device.id).unwrap());
    assert!(store.devices().unwrap().is_empty());
}

#[test]
fn an_unused_conversation_is_reused() {
    let store = Store::in_memory().unwrap();
    let first = store.create_conversation().unwrap();
    assert_eq!(store.create_conversation().unwrap().id, first.id);
}

#[tokio::test(start_paused = true)]
async fn shutting_down_leaves_no_worker_behind() {
    let (engine, conversation) = engine();
    let mut events = engine.subscribe();
    let first = say(&engine, &conversation, "slow");
    let second = say(&engine, &conversation, "hi");
    until(&mut events, &first.id, |s| s == TurnStatus::Streaming).await;

    engine.shut_down().await;
    tokio::time::sleep(std::time::Duration::from_secs(60)).await;
    let status = |id: &str| engine.store().turn(id).unwrap().status;
    assert_eq!(status(&first.id), TurnStatus::Cancelled);
    assert_eq!(
        status(&second.id),
        TurnStatus::Queued,
        "left for the next host"
    );
    let late = say(&engine, &conversation, "late");
    tokio::time::sleep(std::time::Duration::from_secs(60)).await;
    assert_eq!(status(&late.id), TurnStatus::Queued);
}

#[tokio::test(start_paused = true)]
async fn a_turn_left_behind_can_still_be_stopped() {
    let (engine, conversation) = engine();
    let mut events = engine.subscribe();
    let turn = say(&engine, &conversation, "hi");
    until(&mut events, &turn.id, TurnStatus::is_terminal).await;
    // As if the final write had failed.
    engine
        .store()
        .set_status(&turn.id, TurnStatus::Streaming)
        .unwrap();
    engine.cancel_turn(&turn.id).unwrap();
    assert_eq!(
        engine.store().turn(&turn.id).unwrap().status,
        TurnStatus::Cancelled
    );
}
