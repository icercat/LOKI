use super::*;
use crate::HeuristicCounter;
use async_trait::async_trait;
use futures::stream;
use loki_core::slots::{
    ContextBuilder, MemoryNote, ModelDescriptor, ModelError, ModelHealth, ModelStream, ToolCall,
    WireRequest,
};

struct Chat {
    mode: &'static str,
    requests: Mutex<Vec<ModelRequest>>,
}

impl Chat {
    fn new(mode: &'static str) -> Self {
        Self {
            mode,
            requests: Mutex::default(),
        }
    }
}

#[async_trait]
impl ModelProvider for Chat {
    fn descriptor(&self) -> ModelDescriptor {
        ModelDescriptor {
            kind: "fake".into(),
            model: "current".into(),
            context_tokens: 8192,
            max_output_tokens: 1024,
        }
    }
    async fn health(&self) -> Result<ModelHealth, ModelError> {
        unreachable!()
    }
    fn wire_request(&self, _: &ModelRequest) -> WireRequest {
        unreachable!()
    }
    async fn stream_chat(&self, request: ModelRequest) -> Result<ModelStream, ModelError> {
        self.requests.lock().unwrap().push(request);
        let mut events = vec![ModelEvent::ReasoningDelta("hidden".into())];
        match self.mode {
            "service" => {
                return Err(ModelError::Interrupted {
                    detail: "internal".into(),
                });
            }
            "timeout" => return Ok(Box::pin(stream::pending())),
            "tool" => events.push(ModelEvent::ToolCall(ToolCall {
                name: "example".into(),
                id: "id".into(),
                arguments: "{}".into(),
            })),
            "format" => events.push(ModelEvent::TextDelta("<think>private</think>".into())),
            "length" => events.push(ModelEvent::TextDelta("過長".repeat(500))),
            "empty" => {}
            _ => events.push(ModelEvent::TextDelta("已選擇藍色版面".into())),
        }
        if self.mode != "interrupted" {
            events.push(ModelEvent::Completed {
                finish: if self.mode == "incomplete" {
                    FinishReason::Length
                } else {
                    FinishReason::Stop
                },
                usage: Some(Usage {
                    prompt_tokens: 898,
                    output_tokens: 42,
                }),
            });
        }
        Ok(Box::pin(stream::iter(events.into_iter().map(Ok))))
    }
}

fn data(n: u32) -> ContextInput {
    ContextInput {
        system_prompt: "role".into(),
        user_message: "今晚要做什麼？".into(),
        budget_tokens: 2400,
        memories: Vec::new(),
        history: (0..n * 2)
            .map(|i| StoredMessage {
                id: format!("m{i}"),
                position: i / 2,
                role: if i % 2 == 0 {
                    Role::User
                } else {
                    Role::Assistant
                },
                content: if i == 0 {
                    "決定使用藍色。".into()
                } else {
                    format!("message {i} {}", "範例".repeat(28))
                },
            })
            .collect(),
    }
}

#[tokio::test]
async fn exact_prefix_is_quoted_and_reused_only_in_its_own_chat() {
    let builder = RecentMessages::new(Box::new(HeuristicCounter));
    let model = Chat::new("ok");
    let mut input = data(12);
    input.memories.push(MemoryNote {
        id: "old".into(),
        text: "不應重複".into(),
        day: "2026-01-01".into(),
        position: Some(0),
    });
    let answer = builder
        .build_turn(input.clone(), "a", 80, &model)
        .await
        .unwrap();
    let stats = answer.compression.unwrap();
    assert!(stats.before_tokens > stats.after_tokens && !stats.reused && !stats.sampled);
    assert_eq!(stats.usage.unwrap().output_tokens, 42);
    assert_eq!(answer.omitted, 0);
    assert_eq!(stats.messages as usize + answer.included.len(), 24);
    assert!(answer.included.len() >= 6 && answer.remembered.is_empty());
    assert!(answer.estimated_tokens <= input.budget_tokens);
    assert!(
        answer
            .messages
            .iter()
            .map(|m| builder.cost(&m.content))
            .sum::<u32>()
            <= answer.estimated_tokens
    );
    assert!(!answer.messages[0].content.contains("已選擇"));
    assert!(answer.messages[1].content.contains("已選擇藍色版面"));
    assert_eq!(answer.messages[1].role, Role::User);
    assert_eq!(answer.messages[2].role, Role::Assistant);
    assert_eq!(answer.messages[3].role, Role::User);
    assert_eq!(answer.messages.last().unwrap().content, input.user_message);
    assert_eq!(
        answer.messages[answer.messages.len() - 2].content,
        input.history.last().unwrap().content
    );
    {
        let requests = model.requests.lock().unwrap();
        assert_eq!(requests.len(), 1);
        let req = &requests[0];
        assert!(req.tools.is_empty() && req.messages.len() == 2);
        assert!(req.messages[1].content.contains("決定使用藍色"));
        assert!(
            !req.messages[1].content.contains("今晚")
                && !req.messages[1].content.contains("message 23")
        );
    }
    let second = builder
        .build_turn(data(13), "a", 80, &model)
        .await
        .unwrap()
        .compression
        .unwrap();
    assert!(second.reused && second.usage.is_none());
    assert!(
        !builder
            .build_turn(data(13), "b", 80, &model)
            .await
            .unwrap()
            .compression
            .unwrap()
            .reused
    );
    let mut changed = data(13);
    changed.history[0].content = "改成紅色。".into();
    assert!(
        !builder
            .build_turn(changed.clone(), "a", 80, &model)
            .await
            .unwrap()
            .compression
            .unwrap()
            .reused
    );
    builder.forget("a");
    assert!(
        !builder
            .build_turn(changed, "a", 80, &model)
            .await
            .unwrap()
            .compression
            .unwrap()
            .reused
    );
    assert_eq!(model.requests.lock().unwrap().len(), 4);
}

#[tokio::test]
async fn renews_with_only_the_previous_digest_and_newly_aged_messages() {
    let builder = RecentMessages::new(Box::new(HeuristicCounter));
    let model = Chat::new("ok");
    for n in [12, 20] {
        let built = builder
            .build_turn(data(n), "chat", 80, &model)
            .await
            .unwrap();
        assert!(!built.compression.unwrap().reused);
        assert!(built.included.len() >= 6);
    }
    let requests = model.requests.lock().unwrap();
    assert_eq!(requests.len(), 2);
    let payload = &requests[1].messages[1].content;
    assert!(payload.contains("已選擇藍色版面"));
    assert!(!payload.contains("決定使用藍色") && !payload.contains("message 39"));
}

#[tokio::test(start_paused = true)]
async fn failed_and_incomplete_summaries_retain_real_quotes_without_executing_tools() {
    let builder = RecentMessages::new(Box::new(HeuristicCounter));
    for mode in [
        "empty",
        "service",
        "tool",
        "format",
        "incomplete",
        "interrupted",
        "length",
        "timeout",
    ] {
        let built = builder
            .build_turn(data(12), mode, 80, &Chat::new(mode))
            .await
            .unwrap();
        let stats = built.compression.unwrap();
        assert_eq!(stats.fallback.as_deref(), Some(mode));
        assert!(built.messages[1].content.contains("決定使用藍色。"));
        assert!(!built.messages.iter().any(|m| m.content.contains("hidden")
            || m.content.contains("private")
            || !m.tool_calls.is_empty()));
        assert!(built.estimated_tokens <= 2400 && stats.before_tokens > stats.after_tokens);
    }
}

#[tokio::test]
async fn short_disabled_and_impossible_prompts_never_call_the_summarizer() {
    let builder = RecentMessages::new(Box::new(HeuristicCounter));
    let model = Chat::new("ok");
    let plain = builder.build(data(12)).await;
    assert_eq!(plain, builder.build_turn(data(12), "a", 0, &model).await);
    assert!(
        builder
            .build_turn(data(3), "a", 80, &model)
            .await
            .unwrap()
            .compression
            .is_none()
    );
    let mut too_long = data(12);
    too_long.user_message = "很長".repeat(2000);
    assert!(builder.build_turn(too_long, "a", 80, &model).await.is_err());
    assert!(model.requests.lock().unwrap().is_empty());
}

#[tokio::test]
async fn very_long_input_is_sampled_within_budget_and_fallback_handles_unicode() {
    let builder = RecentMessages::new(Box::new(HeuristicCounter));
    let model = Chat::new("service");
    let mut input = data(14);
    input.history[0].content = "重要決定🧊".repeat(50000);
    input.budget_tokens = 1200;
    let built = builder.build_turn(input, "chat", 80, &model).await.unwrap();
    let info = built.compression.unwrap();
    assert!(info.sampled && info.fallback.is_some());
    assert!(built.estimated_tokens <= 1200);
    assert!(built.messages[1].content.contains("重要決定"));
    let req = model.requests.lock().unwrap();
    assert!(
        req[0]
            .messages
            .iter()
            .map(|m| builder.cost(&m.content))
            .sum::<u32>()
            <= 7168
    );
}
