//! Work that takes many steps, with a model that decides from what it is sent.

use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

use futures::{StreamExt, stream};
use loki_core::{
    Engine, EngineSettings, Event, Origin, Parts, new_id,
    slots::{
        FinishReason, ModelDescriptor, ModelError, ModelEvent, ModelHealth, ModelProvider,
        ModelRequest, ModelStream, Permission, Role, Tool, ToolCall, ToolError, ToolOutput,
        ToolSpec, WireRequest,
    },
    store::NewTurn,
};
use loki_protocol::{TurnStatus, TurnView};
use loki_providers::{HeuristicCounter, RecentMessages};
use loki_stores::Sqlite;
use serde_json::{Value, json};
use tokio::sync::broadcast::Receiver;

type Decide = fn(&ModelRequest) -> Vec<ModelEvent>;

struct Model {
    decide: Decide,
    context_tokens: u32,
    heard: Arc<Mutex<Vec<ModelRequest>>>,
}

#[async_trait::async_trait]
impl ModelProvider for Model {
    fn descriptor(&self) -> ModelDescriptor {
        ModelDescriptor {
            kind: "test".into(),
            model: "test".into(),
            context_tokens: self.context_tokens,
            max_output_tokens: 1_000,
        }
    }

    async fn health(&self) -> Result<ModelHealth, ModelError> {
        Ok(ModelHealth {
            model_available: Some(true),
        })
    }

    fn wire_request(&self, _: &ModelRequest) -> WireRequest {
        WireRequest {
            endpoint: "test".into(),
            body: Value::Null,
        }
    }

    async fn stream_chat(&self, request: ModelRequest) -> Result<ModelStream, ModelError> {
        let events = (self.decide)(&request);
        self.heard.lock().unwrap().push(request);
        Ok(stream::iter(events.into_iter().map(Ok)).boxed())
    }
}

/// Takes a second, and counts how many went on at the same time.
#[derive(Default)]
struct Look {
    calls: AtomicUsize,
    now: AtomicUsize,
    most: AtomicUsize,
}

#[async_trait::async_trait]
impl Tool for Look {
    fn spec(&self) -> Option<ToolSpec> {
        Some(ToolSpec {
            name: "look".into(),
            description: "test".into(),
            parameters: json!({ "type": "object" }),
        })
    }

    fn permission(&self, _: &Value) -> Result<Permission, ToolError> {
        Ok(Permission::Free)
    }

    async fn call(&self, arguments: Value) -> Result<ToolOutput, ToolError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        let now = self.now.fetch_add(1, Ordering::SeqCst) + 1;
        self.most.fetch_max(now, Ordering::SeqCst);
        tokio::time::sleep(Duration::from_secs(1)).await;
        self.now.fetch_sub(1, Ordering::SeqCst);
        Ok(ToolOutput {
            text: format!("saw {} {}", arguments["at"], "x".repeat(2_000)),
            play: None,
        })
    }
}

struct Scene {
    engine: Engine,
    conversation: String,
    look: Arc<Look>,
    heard: Arc<Mutex<Vec<ModelRequest>>>,
}

async fn scene(decide: Decide, context_tokens: u32) -> Scene {
    let look = Arc::<Look>::default();
    let heard = Arc::default();
    let engine = Engine::new(
        Parts {
            store: Arc::new(Sqlite::in_memory().unwrap()),
            model: Arc::new(Model {
                decide,
                context_tokens,
                heard: Arc::clone(&heard),
            }),
            context: Arc::new(RecentMessages::new(Box::new(HeuristicCounter))),
            tools: vec![Arc::clone(&look) as Arc<dyn Tool>],
            memories: None,
            guard: None,
            dreamer: None,
        },
        EngineSettings {
            system_prompt: "You are Loki.".into(),
            components: false,
        },
    );
    let conversation = engine.create_conversation().await.unwrap().id;
    Scene {
        engine,
        conversation,
        look,
        heard,
    }
}

impl Scene {
    async fn say(&self, text: &str) -> TurnView {
        self.say_from(text, Origin::Host).await
    }

    async fn say_from(&self, text: &str, origin: Origin) -> TurnView {
        let new = NewTurn {
            turn_id: &new_id(),
            conversation_id: &self.conversation,
            text,
            device: "test",
        };
        self.engine.start_turn(&new, origin).await.unwrap()
    }

    fn heard(&self) -> Vec<ModelRequest> {
        self.heard.lock().unwrap().clone()
    }
}

async fn end_of(events: &mut Receiver<Event>, id: &str) -> TurnView {
    loop {
        if let Event::TurnStatus(turn) = events.recv().await.unwrap()
            && turn.id == id
            && turn.status.is_terminal()
        {
            return turn;
        }
    }
}

fn look_at(at: usize) -> ModelEvent {
    ModelEvent::ToolCall(ToolCall {
        id: format!("c{at}"),
        name: "look".into(),
        arguments: json!({ "at": at }).to_string(),
    })
}

fn end(finish: FinishReason) -> ModelEvent {
    ModelEvent::Completed {
        finish,
        usage: None,
    }
}

fn answer(text: String) -> Vec<ModelEvent> {
    vec![ModelEvent::TextDelta(text), end(FinishReason::Stop)]
}

fn results(request: &ModelRequest) -> usize {
    let messages = request.messages.iter();
    messages.filter(|it| it.role == Role::Tool).count()
}

#[tokio::test(start_paused = true)]
async fn work_goes_on_for_many_steps_in_a_small_context() {
    let scene = scene(
        |request| match results(request) {
            20 => answer("done".into()),
            step => vec![look_at(step), end(FinishReason::Stop)],
        },
        8_000,
    )
    .await;
    let mut events = scene.engine.subscribe();
    let turn = scene.say("go").await;
    let done = end_of(&mut events, &turn.id).await;
    assert_eq!(done.status, TurnStatus::Completed);
    assert_eq!(done.reply_text, "done");
    assert_eq!(scene.look.calls.load(Ordering::SeqCst), 20);
    // Every call still has its answer, however short it became.
    let last = scene.heard().pop().unwrap();
    assert!(!last.tools.is_empty());
    let (mut asked, mut answered) = (Vec::new(), Vec::new());
    for message in &last.messages {
        asked.extend(message.tool_calls.iter().map(|call| call.id.clone()));
        answered.extend(message.tool_call_id.clone());
    }
    assert_eq!(asked, answered);
}

#[tokio::test(start_paused = true)]
async fn harmless_calls_of_one_message_run_side_by_side() {
    let scene = scene(
        |request| match results(request) {
            0 => vec![look_at(1), look_at(2), look_at(3), end(FinishReason::Stop)],
            count => answer(format!("{count}")),
        },
        16_000,
    )
    .await;
    let mut events = scene.engine.subscribe();
    let turn = scene.say("go").await;
    assert_eq!(end_of(&mut events, &turn.id).await.reply_text, "3");
    assert_eq!(scene.look.most.load(Ordering::SeqCst), 3);
    let last = scene.heard().pop().unwrap();
    let order: Vec<_> = last
        .messages
        .iter()
        .filter_map(|message| message.tool_call_id.as_deref())
        .collect();
    assert_eq!(order, ["c1", "c2", "c3"]);
}

#[tokio::test(start_paused = true)]
async fn a_message_sent_meanwhile_joins_the_work() {
    let scene = scene(
        |request| {
            let changed = request
                .messages
                .iter()
                .any(|message| message.role == Role::User && message.content == "only one");
            match (changed, results(request)) {
                (true, count) => answer(format!("after {count}")),
                (false, step) => vec![look_at(step), end(FinishReason::Stop)],
            }
        },
        16_000,
    )
    .await;
    let mut events = scene.engine.subscribe();
    let first = scene.say("look everywhere").await;
    tokio::time::sleep(Duration::from_millis(1_500)).await;
    let second = scene.say("only one").await;
    let handed = end_of(&mut events, &first.id).await;
    assert_eq!(handed.status, TurnStatus::Completed);
    assert_eq!(handed.reply_text, "");
    // What was found so far is not looked for again.
    assert_eq!(end_of(&mut events, &second.id).await.reply_text, "after 2");
    assert_eq!(scene.look.calls.load(Ordering::SeqCst), 2);

    // Later on, both are ordinary messages, and none of them is empty.
    let third = scene.say("only one").await;
    end_of(&mut events, &third.id).await;
    let last = scene.heard().pop().unwrap();
    assert_eq!(results(&last), 0);
    let said = last.messages.iter().skip(1);
    let roles: Vec<_> = said.clone().map(|it| it.role).collect();
    let (user, assistant) = (Role::User, Role::Assistant);
    assert_eq!(roles, [user, assistant, user, assistant, user]);
    assert!(said.clone().all(|it| !it.content.is_empty()));
}

/// Looks twice, unless the user said something else meanwhile.
fn look_twice(request: &ModelRequest) -> Vec<ModelEvent> {
    match results(request) {
        2 => answer("done".into()),
        step => vec![look_at(step), end(FinishReason::Stop)],
    }
}

#[tokio::test(start_paused = true)]
async fn what_another_device_asked_for_never_goes_on_in_a_turn_of_the_host() {
    let scene = scene(look_twice, 16_000).await;
    let mut events = scene.engine.subscribe();
    let first = scene.say_from("look", Origin::Device).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    let second = scene.say("hello").await;
    // It ends by itself, and the host's turn begins without its work.
    assert_eq!(end_of(&mut events, &first.id).await.reply_text, "done");
    end_of(&mut events, &second.id).await;
    let begun = scene.heard().into_iter().find(|request| {
        let last = request.messages.last().unwrap();
        last.role == Role::User && last.content == "hello"
    });
    assert_eq!(results(&begun.unwrap()), 0);
}

#[tokio::test(start_paused = true)]
async fn work_that_was_handed_over_survives_a_second_try() {
    static FAILED: AtomicUsize = AtomicUsize::new(0);
    let scene = scene(
        |request| {
            let is_changed = request.messages.iter().any(|it| it.content == "only one");
            if !is_changed {
                return vec![look_at(results(request)), end(FinishReason::Stop)];
            }
            if FAILED.fetch_add(1, Ordering::SeqCst) == 0 {
                return vec![end(FinishReason::Stop)];
            }
            answer(format!("after {}", results(request)))
        },
        16_000,
    )
    .await;
    let mut events = scene.engine.subscribe();
    scene.say("look everywhere").await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    let second = scene.say("only one").await;
    let failed = end_of(&mut events, &second.id).await;
    assert_eq!(failed.status, TurnStatus::Failed);
    let retried = new_id();
    scene
        .engine
        .retry_turn(&retried, &second.id, "test", Origin::Host)
        .await
        .unwrap();
    assert_eq!(end_of(&mut events, &retried).await.reply_text, "after 1");
}

#[tokio::test(start_paused = true)]
async fn a_long_conversation_leaves_room_for_the_work() {
    let scene = scene(
        |request| {
            let last = request.messages.last().unwrap();
            if last.role == Role::User && last.content.starts_with("chat") {
                return answer("word ".repeat(400));
            }
            look_twice(request)
        },
        8_000,
    )
    .await;
    let mut events = scene.engine.subscribe();
    for index in 0..20 {
        let turn = scene.say(&format!("chat {index}")).await;
        end_of(&mut events, &turn.id).await;
    }
    let turn = scene.say("look").await;
    assert_eq!(end_of(&mut events, &turn.id).await.reply_text, "done");
    let last = scene.heard().pop().unwrap();
    assert!(!last.tools.is_empty());
    assert!(
        last.messages.last().unwrap().content.len() > 2_000,
        "read in full"
    );
}

#[tokio::test(start_paused = true)]
async fn a_message_that_was_cut_off_does_nothing() {
    let scene = scene(
        |request| match request.messages.last() {
            Some(last) if last.role == Role::Tool => answer(last.content.clone()),
            _ => vec![look_at(1), end(FinishReason::Length)],
        },
        16_000,
    )
    .await;
    let mut events = scene.engine.subscribe();
    let turn = scene.say("go").await;
    let done = end_of(&mut events, &turn.id).await;
    assert!(done.reply_text.contains("cut off"), "{}", done.reply_text);
    assert_eq!(scene.look.calls.load(Ordering::SeqCst), 0);
}

#[tokio::test(start_paused = true)]
async fn a_model_that_goes_in_circles_has_to_answer() {
    let scene = scene(
        |request| match request.tools.is_empty() {
            true => answer("enough".into()),
            false => vec![look_at(1), end(FinishReason::Stop)],
        },
        64_000,
    )
    .await;
    let mut events = scene.engine.subscribe();
    let turn = scene.say("go").await;
    assert_eq!(end_of(&mut events, &turn.id).await.reply_text, "enough");
    assert_eq!(scene.look.calls.load(Ordering::SeqCst), 3);
}
