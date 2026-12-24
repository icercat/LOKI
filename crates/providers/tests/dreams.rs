//! What happens while nobody talks.

use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

use futures::stream;
use loki_core::{
    DreamError, Dreamer, Engine, EngineSettings, Event, Memories, Origin, Parts, Store, new_id,
    slots::{
        FinishReason, ModelDescriptor, ModelError, ModelEvent, ModelHealth, ModelProvider,
        ModelRequest, ModelStream, WireRequest,
    },
    store::NewTurn,
};
use loki_protocol::DreamReport;
use loki_providers::{HeuristicCounter, Lexical, RecentMessages, Scripted, ScriptedConfig};
use loki_stores::Sqlite;
use tokio::sync::broadcast::Receiver;

const MINUTE: Duration = Duration::from_secs(60);

/// Says the same every night, after a while. `None` cannot be reached.
struct Sleeper {
    answer: Mutex<Option<&'static str>>,
    after: Duration,
    asked: AtomicUsize,
    seen: Mutex<String>,
}

#[async_trait::async_trait]
impl ModelProvider for Sleeper {
    fn descriptor(&self) -> ModelDescriptor {
        ModelDescriptor {
            kind: "test".into(),
            model: "sleeper".into(),
            context_tokens: 32_768,
            max_output_tokens: 4_096,
        }
    }

    async fn health(&self) -> Result<ModelHealth, ModelError> {
        unreachable!()
    }

    fn wire_request(&self, _: &ModelRequest) -> WireRequest {
        unreachable!()
    }

    async fn stream_chat(&self, request: ModelRequest) -> Result<ModelStream, ModelError> {
        self.asked.fetch_add(1, Ordering::SeqCst);
        assert!(request.tools.is_empty());
        self.seen
            .lock()
            .unwrap()
            .clone_from(&request.messages[1].content);
        tokio::time::sleep(self.after).await;
        let answer = self
            .answer
            .lock()
            .unwrap()
            .ok_or(ModelError::Unauthorized)?;
        let events = [
            Ok(ModelEvent::TextDelta(answer.into())),
            Ok(ModelEvent::Completed {
                finish: FinishReason::Stop,
                usage: None,
            }),
        ];
        Ok(Box::pin(stream::iter(events)))
    }
}

struct Night {
    engine: Engine,
    events: Receiver<Event>,
    conversation: String,
    sleeper: Arc<Sleeper>,
}

async fn night(answer: Option<&'static str>, takes: Duration) -> Night {
    let store: Arc<dyn Store> = Arc::new(Sqlite::in_memory().unwrap());
    let sleeper = Arc::new(Sleeper {
        answer: Mutex::new(answer),
        after: takes,
        asked: AtomicUsize::new(0),
        seen: Mutex::default(),
    });
    let config: ScriptedConfig = toml::from_str("").unwrap();
    let script = "[[reply]]\ntext = \"ok\"\n";
    let memories = Memories::new(Arc::clone(&store), Arc::new(Lexical), 6);
    let engine = Engine::new(
        Parts {
            store,
            model: Arc::new(Scripted::from_script(config, script).unwrap()),
            context: Arc::new(RecentMessages::new(Box::new(HeuristicCounter))),
            tools: Vec::new(),
            memories: Some(Arc::new(memories)),
            guard: None,
            dreamer: Some(Dreamer {
                model: Arc::clone(&sleeper) as _,
                after: 30 * MINUTE,
            }),
        },
        EngineSettings {
            system_prompt: String::new(),
            components: false,
        },
    );
    Night {
        conversation: engine.create_conversation().await.unwrap().id,
        events: engine.subscribe(),
        engine,
        sleeper,
    }
}

impl Night {
    async fn say(&mut self, text: &str) {
        let id = new_id();
        let new = NewTurn {
            turn_id: &id,
            conversation_id: &self.conversation,
            text,
            device: "test",
        };
        self.engine.start_turn(&new, Origin::Host).await.unwrap();
        loop {
            if let Event::TurnStatus(turn) = self.events.recv().await.unwrap()
                && turn.status.is_terminal()
            {
                return;
            }
        }
    }

    fn asked(&self) -> usize {
        self.sleeper.asked.load(Ordering::SeqCst)
    }

    async fn facts(&self) -> Vec<String> {
        let (facts, _) = self.engine.memories().unwrap().list().await.unwrap();
        facts.into_iter().map(|memory| memory.text).collect()
    }
}

const CAT: &str = r#"{"do":"add","fact":"養了一隻叫豆豆的貓","quote":"我家的貓叫豆豆"}"#;

#[tokio::test(start_paused = true)]
async fn after_half_an_hour_of_quiet_it_keeps_what_was_said() {
    let mut night = night(Some(CAT), MINUTE).await;
    night.say("我家的貓叫豆豆").await;
    tokio::time::sleep(29 * MINUTE).await;
    assert_eq!(night.asked(), 0);
    tokio::time::sleep(5 * MINUTE).await;
    assert_eq!(night.facts().await, ["養了一隻叫豆豆的貓"]);
    let expected = DreamReport {
        added: 1,
        ..DreamReport::default()
    };
    let told = std::iter::from_fn(|| night.events.try_recv().ok())
        .any(|event| matches!(event, Event::Dreamt(Some(report)) if report == expected));
    assert!(told);
    // The assistant's own words are none of its business.
    let seen = night.sleeper.seen.lock().unwrap().clone();
    assert!(seen.contains("豆豆") && !seen.contains("\"ok\""));

    // Once a day, whatever else is said.
    night.say("晚安").await;
    tokio::time::sleep(120 * MINUTE).await;
    assert_eq!(night.asked(), 1);

    let store = night.engine.store();
    let change = store.dream_changes(10).await.unwrap().remove(0);
    night.engine.undo_dream_change(&change.id).await.unwrap();
    assert!(night.facts().await.is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_word_ends_the_dream_and_changes_nothing() {
    let mut night = night(Some(CAT), 5 * MINUTE).await;
    night.say("我家的貓叫豆豆").await;
    let engine = night.engine.clone();
    let dreaming = tokio::spawn(async move { engine.dream().await });
    tokio::time::sleep(MINUTE).await;
    assert_eq!(night.asked(), 1);
    assert!(matches!(
        night.engine.dream().await,
        Err(DreamError::Already)
    ));
    night.say("還在嗎").await;
    assert!(matches!(
        dreaming.await.unwrap(),
        Err(DreamError::Interrupted)
    ));
    assert!(night.facts().await.is_empty());
    assert_eq!(night.engine.store().last_dream().await.unwrap(), None);

    // Then it has to be quiet for as long again.
    tokio::time::sleep(29 * MINUTE).await;
    assert_eq!(night.asked(), 1);
    tokio::time::sleep(10 * MINUTE).await;
    assert_eq!(night.facts().await.len(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_model_that_is_away_is_asked_again_later() {
    let mut night = night(None, MINUTE).await;
    night.say("我家的貓叫豆豆").await;
    tokio::time::sleep(80 * MINUTE).await;
    assert_eq!(night.asked(), 1);
    *night.sleeper.answer.lock().unwrap() = Some(CAT);
    tokio::time::sleep(30 * MINUTE).await;
    assert_eq!(night.asked(), 2);
    assert_eq!(night.facts().await.len(), 1);
}

#[tokio::test(start_paused = true)]
async fn nothing_said_means_nothing_to_dream_about() {
    let night = night(Some("NONE"), MINUTE).await;
    tokio::time::sleep(300 * MINUTE).await;
    assert_eq!(night.asked(), 0);
    let report = night.engine.dream().await.unwrap();
    assert_eq!((report, night.asked()), (DreamReport::default(), 0));

    // On request the memories alone are worth a look.
    let memories = night.engine.memories().unwrap();
    memories.remember("對花生過敏").await.unwrap();
    memories.remember("不能吃花生").await.unwrap();
    *night.sleeper.answer.lock().unwrap() =
        Some(r#"{"do":"merge","ids":[1,2],"fact":"對花生過敏，不能吃"}"#);
    let report = night.engine.dream().await.unwrap();
    assert_eq!(report.merged, 1);
    assert_eq!(night.facts().await, ["對花生過敏，不能吃"]);
}

#[tokio::test(start_paused = true)]
async fn a_long_day_is_gone_through_in_parts() {
    let mut night = night(Some("NONE"), MINUTE).await;
    for _ in 0..25 {
        night.say(&"字".repeat(590)).await;
    }
    night.engine.dream().await.unwrap();
    assert_eq!(night.asked(), 2);
    let last = night.engine.store().last_dream().await.unwrap().unwrap();
    let left = night.engine.store().said_since(last.heard_until, 1).await;
    assert!(left.unwrap().is_empty());
}

#[tokio::test(start_paused = true)]
async fn taking_a_change_back_ends_a_dream_that_does_not_know_of_it() {
    let mut night = night(Some(CAT), MINUTE).await;
    night.say("我家的貓叫豆豆").await;
    night.engine.dream().await.unwrap();
    let store = night.engine.store();
    let change = store.dream_changes(10).await.unwrap().remove(0);

    night.say("我家的貓叫豆豆").await;
    let engine = night.engine.clone();
    let dreaming = tokio::spawn(async move { engine.dream().await });
    tokio::time::sleep(MINUTE / 2).await;
    assert!(matches!(
        night.engine.dream().await,
        Err(DreamError::Already)
    ));
    night.engine.undo_dream_change(&change.id).await.unwrap();
    let ended = dreaming.await.unwrap();
    assert!(matches!(ended, Err(DreamError::Interrupted)));
    assert!(night.facts().await.is_empty());
}
