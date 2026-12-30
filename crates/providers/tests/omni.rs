//! Exercise admission and playback without a live server or model.

use std::{sync::Arc, time::Duration};

use futures::{StreamExt, stream};
use loki_core::{
    Engine, EngineSettings, Event, Parts,
    slots::{
        FinishReason, ModelDescriptor, ModelError, ModelEvent, ModelHealth, ModelProvider,
        ModelRequest, ModelStream, OmniInput, WireRequest,
    },
    store::NewTurn,
};
use loki_protocol::TurnStatus;
use loki_providers::{HeuristicCounter, RecentMessages};
use loki_stores::Sqlite;
use serde_json::json;
use tokio::{
    sync::{Notify, mpsc},
    time::timeout,
};

struct Local {
    calls: mpsc::Sender<(String, OmniInput)>,
    release: Notify,
}

#[async_trait::async_trait]
impl ModelProvider for Local {
    fn descriptor(&self) -> ModelDescriptor {
        ModelDescriptor {
            kind: "test".into(),
            model: "test".into(),
            context_tokens: 32_768,
            max_output_tokens: 1_024,
        }
    }

    async fn health(&self) -> Result<ModelHealth, ModelError> {
        Ok(ModelHealth {
            model_available: Some(true),
        })
    }

    fn wire_request(&self, request: &ModelRequest) -> WireRequest {
        WireRequest {
            endpoint: "test".into(),
            body: json!({"messages": format!("{:?}", request.messages)}),
        }
    }

    fn supports_omni(&self) -> bool {
        true
    }

    async fn stream_chat(&self, _: ModelRequest) -> Result<ModelStream, ModelError> {
        panic!("private turn fell back to normal chat")
    }

    async fn stream_omni(
        &self,
        _: ModelRequest,
        id: &str,
        input: OmniInput,
    ) -> Result<ModelStream, ModelError> {
        assert!(self.calls.send((id.to_owned(), input)).await.is_ok());
        self.release.notified().await;
        Ok(stream::iter([
            Ok(ModelEvent::TextDelta("done".into())),
            Ok(ModelEvent::Completed {
                finish: FinishReason::Stop,
                usage: None,
            }),
        ])
        .boxed())
    }
}

fn input(value: &str) -> OmniInput {
    OmniInput {
        audio: Some(value.into()),
        image: None,
        speak: true,
    }
}

#[tokio::test]
async fn media_stays_with_one_turn_and_only_the_originating_device_can_play_it() {
    let (calls, mut seen) = mpsc::channel(4);
    let model = Arc::new(Local {
        calls,
        release: Notify::new(),
    });
    let engine = Engine::new(
        Parts {
            store: Arc::new(Sqlite::in_memory().unwrap()),
            model: model.clone(),
            context: Arc::new(RecentMessages::new(Box::new(HeuristicCounter))),
            tools: vec![],
            memories: None,
            guard: None,
            dreamer: None,
        },
        EngineSettings {
            system_prompt: String::new(),
            components: false,
        },
    );
    let (one, _) = engine.store().add_device("same").await.unwrap();
    let (two, _) = engine.store().add_device("same").await.unwrap();
    let origin = Some(one.id.as_str());
    let other = Some(two.id.as_str());
    let conversation = engine.create_conversation().await.unwrap();
    let turn = |id| NewTurn {
        turn_id: id,
        conversation_id: &conversation.id,
        text: "🎙️ 語音訊息",
        device: "same",
    };
    let mut events = engine.subscribe();
    timeout(Duration::from_secs(5), async {
        engine
            .start_omni_turn(&turn("a"), origin, input("private-1"))
            .await
            .unwrap();
        let (id, media) = seen.recv().await.unwrap();
        assert_eq!(id, "a");
        assert_eq!(media.audio.as_deref(), Some("private-1"));
        assert!(!engine.can_play_omni("a", origin).await);
        engine
            .start_omni_turn(&turn("b"), origin, input("private-2"))
            .await
            .unwrap();
        engine
            .start_omni_turn(&turn("b"), other, input("replacement"))
            .await
            .unwrap();
        engine
            .start_omni_turn(&turn("c"), origin, input("private-3"))
            .await
            .unwrap();
        engine.cancel_turn("c").await.unwrap();
        model.release.notify_one();
        let (id, media) = seen.recv().await.unwrap();
        assert_eq!(id, "b");
        assert_eq!(media.audio.as_deref(), Some("private-2"));
        model.release.notify_one();
        loop {
            if let Event::TurnStatus(turn) = events.recv().await.unwrap()
                && turn.id == "b"
                && turn.status.is_terminal()
            {
                assert_eq!(turn.status, TurnStatus::Completed);
                break;
            }
        }
        assert!(engine.can_play_omni("b", origin).await);
        assert!(!engine.can_play_omni("b", other).await);
        assert!(!engine.can_play_omni("b", None).await);
        assert!(!engine.can_play_omni("c", origin).await);
        let trace = engine.store().trace("b").await.unwrap();
        assert!(!serde_json::to_string(&trace).unwrap().contains("private-"));
        assert!(
            !format!("{:?}", engine.snapshot(&conversation.id).await.unwrap()).contains("private-")
        );
        engine.store().revoke_device(&one.id).await.unwrap();
        assert!(!engine.can_play_omni("b", origin).await);
        engine.shut_down().await;
        assert!(seen.try_recv().is_err());
    })
    .await
    .unwrap();
}
