//! What a yes for a while covers when files are changed, from the model's call
//! to the file on the disk.

use std::{fs, path::Path, sync::Arc};

use futures::{StreamExt, stream};
use loki_core::{
    Engine, EngineSettings, Event, Origin, Parts, Reply, new_id,
    slots::{
        FinishReason, ModelDescriptor, ModelError, ModelEvent, ModelHealth, ModelProvider,
        ModelRequest, ModelStream, Role, ToolCall, WireRequest,
    },
    store::NewTurn,
};
use loki_protocol::{Question, TurnStatus};
use loki_providers::{
    AvatarStage, CommandsConfig, HeuristicCounter, RecentMessages, ToolsConfig, Workshop,
    build_tools,
};
use loki_stores::Sqlite;
use serde_json::{Value, json};
use tokio::sync::broadcast::Receiver;

/// Writes the file it is told to, then says that it is done.
struct Writer;

#[async_trait::async_trait]
impl ModelProvider for Writer {
    fn descriptor(&self) -> ModelDescriptor {
        ModelDescriptor {
            kind: "test".into(),
            model: "test".into(),
            context_tokens: 100_000,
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
        let last = request.messages.last().unwrap();
        let end = |finish| ModelEvent::Completed {
            finish,
            usage: None,
        };
        let events = match last.role {
            Role::User => vec![
                ModelEvent::ToolCall(ToolCall {
                    id: "c".into(),
                    name: "write_file".into(),
                    arguments: json!({ "path": last.content, "content": "x\n" }).to_string(),
                }),
                end(FinishReason::Stop),
            ],
            _ => vec![
                ModelEvent::TextDelta("done".into()),
                end(FinishReason::Stop),
            ],
        };
        Ok(stream::iter(events.into_iter().map(Ok)).boxed())
    }
}

/// Says yes for a while to whatever is asked, and returns the question.
async fn ask_for(
    engine: &Engine,
    events: &mut Receiver<Event>,
    conversation: &str,
    path: &str,
) -> Option<Question> {
    let id = new_id();
    let new = NewTurn {
        turn_id: &id,
        conversation_id: conversation,
        text: path,
        device: "test",
    };
    engine.start_turn(&new, Origin::Host).await.unwrap();
    let mut asked = None;
    loop {
        let Event::TurnStatus(turn) = events.recv().await.unwrap() else {
            continue;
        };
        if let Some(question) = turn.pending.filter(|_| turn.id == id) {
            let reply = Reply {
                allow: true,
                lasting: true,
                device: "test".into(),
                picture: None,
            };
            let call_id = question.call.call_id.clone();
            engine.answer_tool(&id, &call_id, reply).await;
            asked = Some(question);
        } else if turn.id == id && turn.status.is_terminal() {
            assert_eq!(turn.status, TurnStatus::Completed);
            return asked;
        }
    }
}

/// With tools that may change files in the folder `open`.
fn engine(root: &Path) -> Engine {
    let (open, data) = (root.join("open"), root.join("data"));
    fs::create_dir_all(&open).unwrap();
    fs::create_dir_all(&data).unwrap();
    let workshop = Workshop {
        memories: None,
        stage: &Arc::<AvatarStage>::default(),
        commands: &CommandsConfig::default(),
        data_dir: &data,
        inbox: &data.join("inbox"),
        searcher: None,
        eyes: None,
        screens: &Arc::default(),
        key_names: &[],
    };
    let config = ToolsConfig {
        folders: vec![open.clone()],
        write: true,
        ..ToolsConfig::default()
    };
    Engine::new(
        Parts {
            store: Arc::new(Sqlite::in_memory().unwrap()),
            model: Arc::new(Writer),
            context: Arc::new(RecentMessages::new(Box::new(HeuristicCounter))),
            tools: build_tools(&config, &workshop).unwrap(),
            memories: None,
            guard: None,
            dreamer: None,
        },
        EngineSettings {
            system_prompt: "You are Loki.".into(),
            components: false,
        },
    )
}

#[tokio::test]
async fn what_runs_by_itself_is_asked_about_every_time() {
    let root = tempfile::tempdir().unwrap();
    let engine = engine(root.path());
    let conversation = engine.create_conversation().await.unwrap().id;
    let mut events = engine.subscribe();
    for (name, may_last) in [
        ("run.ps1", Some(false)),
        // The yes above was for one file, although more was asked for.
        ("a.md", Some(true)),
        ("b.md", None),
        ("package.json", Some(false)),
        ("Startup/c.txt", Some(false)),
        ("d.md", None),
    ] {
        let path = root.path().join("open").join(name);
        let text = path.display().to_string();
        let asked = ask_for(&engine, &mut events, &conversation, &text).await;
        assert_eq!(asked.map(|question| question.may_last), may_last, "{name}");
        assert_eq!(fs::read_to_string(&path).unwrap(), "x\n");
    }
}
