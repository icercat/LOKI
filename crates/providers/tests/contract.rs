//! What every implementation of a stable slot must satisfy. A new
//! implementation joins by calling the matching `*_contract` function.

use futures::StreamExt;
use loki_core::slots::{
    ContextBuilder, ContextError, ContextInput, MemoryNote, ModelEvent, ModelMessage,
    ModelProvider, ModelRequest, Role, StoredMessage, TokenCounter,
};
use loki_providers::{
    AnthropicCompatible, AnthropicConfig, HeuristicCounter, OpenAiCompatible, OpenAiConfig,
    RecentMessages, Scripted, ScriptedConfig,
};
use serde_json::json;
use wiremock::{
    Mock, MockServer, ResponseTemplate,
    matchers::{method, path},
};

fn request(text: &str) -> ModelRequest {
    ModelRequest {
        messages: vec![ModelMessage::new(Role::User, text)],
        tools: Vec::new(),
    }
}

async fn model_contract(model: &dyn ModelProvider) {
    let descriptor = model.descriptor();
    assert!(!descriptor.kind.is_empty() && !descriptor.model.is_empty());
    assert!(descriptor.max_output_tokens < descriptor.context_tokens);

    model.health().await.expect("healthy");

    let wire = model.wire_request(&request("哈囉"));
    assert!(!wire.endpoint.is_empty());
    assert!(
        wire.body.to_string().contains("哈囉"),
        "the trace shows the prompt"
    );

    let events: Vec<_> = model
        .stream_chat(request("哈囉"))
        .await
        .expect("opens")
        .map(|event| event.expect("no errors"))
        .collect()
        .await;
    let (last, before) = events.split_last().expect("not empty");
    assert!(
        matches!(last, ModelEvent::Completed { .. }),
        "completion is last"
    );
    assert!(
        before
            .iter()
            .all(|event| !matches!(event, ModelEvent::Completed { .. })),
        "completion happens once"
    );
    assert!(
        before
            .iter()
            .any(|event| matches!(event, ModelEvent::TextDelta(text) if !text.is_empty()))
    );
}

async fn context_contract(builder: &dyn ContextBuilder) {
    let history: Vec<_> = (0..40)
        .map(|index| StoredMessage {
            id: index.to_string(),
            position: index / 2,
            role: if index % 2 == 0 {
                Role::User
            } else {
                Role::Assistant
            },
            content: format!("message number {index}"),
        })
        .collect();
    let memories: Vec<_> = (0..4)
        .map(|index| MemoryNote {
            id: format!("m{index}"),
            text: format!("memory {index}"),
            day: "2026-12-24".into(),
            // The first one retells the newest exchange of this conversation.
            position: (index == 0).then_some(19),
        })
        .collect();
    let input = |budget_tokens| ContextInput {
        system_prompt: "system".into(),
        history: history.clone(),
        user_message: "newest".into(),
        memories: memories.clone(),
        budget_tokens,
    };

    for budget in [30, 100, 200, 10_000] {
        let built = builder.build(input(budget)).await.expect("fits");
        assert!(built.estimated_tokens <= budget);
        assert_eq!(built.messages.first().unwrap().role, Role::System);
        assert_eq!(built.messages.last().unwrap().content, "newest");
        assert_eq!(built.included.len() + built.omitted as usize, history.len());
        assert_eq!(built.messages.len(), built.included.len() + 2);
        assert_ne!(
            built.messages[1].role,
            Role::Assistant,
            "no orphaned replies"
        );
    }
    let roomy = builder.build(input(10_000)).await.unwrap();
    assert_eq!(roomy.omitted, 0);
    assert_eq!(roomy.remembered, ["m1", "m2", "m3"], "nothing twice");
    assert!(roomy.messages[0].content.contains("memory 1"));
    assert!(matches!(
        builder.build(input(3)).await,
        Err(ContextError::MessageTooLong { .. })
    ));
}

fn counter_contract(counter: &dyn TokenCounter) {
    assert_eq!(counter.count(""), 0);
    for text in ["a", "你", "🙂", " "] {
        assert!(counter.count(text) >= 1);
        assert!(counter.count(&text.repeat(50)) > counter.count(text));
    }
}

#[tokio::test(start_paused = true)]
async fn scripted_model() {
    let config: ScriptedConfig = toml::from_str("").unwrap();
    model_contract(&Scripted::new(config).unwrap()).await;
}

#[tokio::test]
async fn openai_compatible_model() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/v1/models"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"data": [{"id": "m"}]})))
        .mount(&server)
        .await;
    let sse = concat!(
        "data: {\"choices\":[{\"delta\":{\"role\":\"assistant\",\"content\":\"\"}}]}\n\n",
        "data: {\"choices\":[{\"delta\":{\"content\":\"嗨\"}}]}\n\n",
        "data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n",
        "data: {\"choices\":[],\"usage\":{\"prompt_tokens\":5,\"completion_tokens\":1}}\n\n",
        "data: [DONE]\n\n",
    );
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .respond_with(ResponseTemplate::new(200).set_body_raw(sse, "text/event-stream"))
        .mount(&server)
        .await;
    let config: OpenAiConfig = toml::from_str(&format!(
        "base_url = \"{}/v1\"\nmodel = \"m\"",
        server.uri()
    ))
    .unwrap();
    model_contract(&OpenAiCompatible::new(config, None).unwrap()).await;
}

#[tokio::test]
async fn anthropic_compatible_model() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/v1/models"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"data": [{"id": "m"}]})))
        .mount(&server)
        .await;
    let sse = concat!(
        "data: {\"type\":\"message_start\",\"message\":{\"usage\":{\"input_tokens\":5}}}\n\n",
        "data: {\"type\":\"content_block_start\",\"index\":0,\"content_block\":{\"type\":\"text\",\"text\":\"\"}}\n\n",
        "data: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"text_delta\",\"text\":\"嗨\"}}\n\n",
        "data: {\"type\":\"content_block_stop\",\"index\":0}\n\n",
        "data: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"end_turn\"},\"usage\":{\"output_tokens\":1}}\n\n",
        "data: {\"type\":\"message_stop\"}\n\n",
    );
    Mock::given(method("POST"))
        .and(path("/v1/messages"))
        .respond_with(ResponseTemplate::new(200).set_body_raw(sse, "text/event-stream"))
        .mount(&server)
        .await;
    let config: AnthropicConfig =
        toml::from_str(&format!("base_url = \"{}\"\nmodel = \"m\"", server.uri())).unwrap();
    model_contract(&AnthropicCompatible::new(config, None).unwrap()).await;
}

#[tokio::test]
async fn recent_messages_context() {
    context_contract(&RecentMessages::new(Box::new(HeuristicCounter))).await;
}

#[test]
fn heuristic_counter() {
    counter_contract(&HeuristicCounter);
}
