//! The real wire format, including the ways services misbehave.

use std::time::Duration;

use futures::StreamExt;
use loki_core::slots::{
    FinishReason, ModelError, ModelEvent, ModelMessage, ModelProvider, ModelRequest, Role,
    TimeoutPhase, ToolCall, ToolSpec,
};
use loki_protocol::Usage;
use loki_providers::{OPENAI, OpenAiCompatible, OpenAiConfig, list_models};
use serde_json::{Value, json};
use wiremock::{
    Mock, MockServer, ResponseTemplate,
    matchers::{header, method, path},
};

fn provider(base: &str, extra: &str, key: Option<&str>) -> OpenAiCompatible {
    let config: OpenAiConfig =
        toml::from_str(&format!("base_url = \"{base}\"\nmodel = \"m\"\n{extra}")).unwrap();
    OpenAiCompatible::new(config, key.map(str::to_owned)).unwrap()
}

fn hello() -> ModelRequest {
    ModelRequest {
        messages: vec![ModelMessage::new(Role::User, "hi")],
        tools: Vec::new(),
    }
}

async fn answer(response: ResponseTemplate) -> Result<Vec<ModelEvent>, ModelError> {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(response)
        .mount(&server)
        .await;
    let stream = provider(&server.uri(), "", None)
        .stream_chat(hello())
        .await?;
    let events: Vec<_> = stream.collect().await;
    events.into_iter().collect()
}

fn sse(chunks: &[Value], done: bool) -> ResponseTemplate {
    let mut body: String = chunks.iter().map(|c| format!("data: {c}\n\n")).collect();
    if done {
        body.push_str("data: [DONE]\n\n");
    }
    ResponseTemplate::new(200).set_body_raw(body, "text/event-stream")
}

fn text(content: &str) -> Value {
    json!({"choices": [{"delta": {"content": content}}]})
}

fn finish(reason: &str) -> Value {
    json!({"choices": [{"delta": {}, "finish_reason": reason}]})
}

#[tokio::test]
async fn reads_text_reasoning_and_usage() {
    let events = answer(sse(
        &[
            json!({"choices": [{"delta": {"reasoning": "hmm"}}]}),
            json!({"choices": [{"delta": {"reasoning_content": "ok"}}]}),
            text("你"),
            text("好"),
            finish("length"),
            json!({"choices": [], "usage": {"prompt_tokens": 9, "completion_tokens": 2}}),
        ],
        true,
    ))
    .await
    .unwrap();
    assert_eq!(
        events,
        [
            ModelEvent::ReasoningDelta("hmm".into()),
            ModelEvent::ReasoningDelta("ok".into()),
            ModelEvent::TextDelta("你".into()),
            ModelEvent::TextDelta("好".into()),
            ModelEvent::Completed {
                finish: FinishReason::Length,
                usage: Some(Usage {
                    prompt_tokens: 9,
                    output_tokens: 2
                })
            },
        ]
    );
}

#[tokio::test]
async fn accepts_services_that_never_send_done() {
    let events = answer(sse(&[text("a"), finish("stop")], false))
        .await
        .unwrap();
    assert!(matches!(
        events.last(),
        Some(ModelEvent::Completed { usage: None, .. })
    ));
}

#[tokio::test]
async fn a_stream_cut_short_is_an_interruption() {
    let error = answer(sse(&[text("a")], false)).await.unwrap_err();
    assert!(matches!(error, ModelError::Interrupted { .. }));
}

#[tokio::test]
async fn an_error_inside_the_stream_keeps_its_message() {
    let error = answer(sse(&[json!({"error": {"message": "out of memory"}})], true))
        .await
        .unwrap_err();
    assert_eq!(error.to_string(), "out of memory");
}

#[tokio::test]
async fn garbage_is_an_invalid_response() {
    let body = ResponseTemplate::new(200).set_body_raw("data: <html>\n\n", "text/event-stream");
    assert!(matches!(
        answer(body).await.unwrap_err(),
        ModelError::InvalidResponse { .. }
    ));
}

#[tokio::test]
async fn http_errors_map_to_their_meaning() {
    assert_eq!(
        answer(ResponseTemplate::new(401)).await.unwrap_err(),
        ModelError::Unauthorized
    );
    assert_eq!(
        answer(ResponseTemplate::new(429).insert_header("retry-after", "7"))
            .await
            .unwrap_err(),
        ModelError::RateLimited {
            retry_after: Some(Duration::from_secs(7))
        }
    );
    assert_eq!(
        answer(ResponseTemplate::new(404).set_body_string("no such model"))
            .await
            .unwrap_err(),
        ModelError::Rejected {
            status: 404,
            body: "no such model".into()
        }
    );
}

#[tokio::test]
async fn a_closed_port_is_unreachable() {
    let provider = provider("http://127.0.0.1:1/v1", "", None);
    assert!(matches!(
        provider.stream_chat(hello()).await.err().unwrap(),
        ModelError::Unreachable { .. }
    ));
    assert!(matches!(
        provider.health().await.unwrap_err(),
        ModelError::Unreachable { .. }
    ));
}

#[tokio::test]
async fn a_silent_service_times_out() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200).set_delay(Duration::from_secs(5)))
        .mount(&server)
        .await;
    let provider = provider(&server.uri(), "first_token_timeout_seconds = 1", None);
    assert_eq!(
        provider.stream_chat(hello()).await.err().unwrap(),
        ModelError::TimedOut {
            phase: TimeoutPhase::FirstToken
        }
    );
}

#[tokio::test]
async fn the_key_is_sent_but_never_recorded() {
    let server = MockServer::start().await;
    Mock::given(path("/models"))
        .and(header("authorization", "Bearer s3cret"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"data": [{"id": "other"}]})))
        .mount(&server)
        .await;
    let provider = provider(&server.uri(), "temperature = 0.6", Some("s3cret"));
    assert_eq!(
        provider.health().await.unwrap().model_available,
        Some(false)
    );
    let wire = provider.wire_request(&hello());
    assert!(!format!("{wire:?}").contains("s3cret"));
    assert_eq!(wire.body["temperature"], json!(0.6));
    assert!(wire.body.get("reasoning_effort").is_none());
    assert_eq!(
        list_models(OPENAI, &server.uri(), Some("s3cret"))
            .await
            .unwrap(),
        ["other"]
    );
}

fn piece(value: Value) -> Value {
    json!({"choices": [{"delta": {"tool_calls": [value]}}]})
}

fn calls(events: Vec<ModelEvent>) -> Vec<ToolCall> {
    events
        .into_iter()
        .filter_map(|event| match event {
            ModelEvent::ToolCall(call) => Some(call),
            _ => None,
        })
        .collect()
}

#[tokio::test]
async fn puts_tool_calls_together_however_they_arrive() {
    let call = |id: &str, name: &str, arguments: &str| ToolCall {
        id: id.into(),
        name: name.into(),
        arguments: arguments.into(),
    };
    // OpenAI: in pieces, told apart by index.
    let pieces = [
        piece(json!({"index": 0, "id": "a", "function": {"name": "one", "arguments": ""}})),
        piece(json!({"index": 0, "function": {"arguments": "{\"x\":"}})),
        piece(json!({"index": 1, "id": "b", "function": {"name": "two", "arguments": "{}"}})),
        piece(json!({"index": 0, "function": {"arguments": "1}"}})),
        finish("tool_calls"),
    ];
    let expected = [call("a", "one", "{\"x\":1}"), call("b", "two", "{}")];
    assert_eq!(calls(answer(sse(&pieces, true)).await.unwrap()), expected);

    // Others: whole, without an index, one with an object and no id.
    let whole = [
        piece(json!({"id": "a", "function": {"name": "one", "arguments": "{\"x\":1}"}})),
        piece(json!({"function": {"name": "two", "arguments": {}}})),
        finish("stop"),
    ];
    let expected = [call("a", "one", "{\"x\":1}"), call("call_1", "two", "{}")];
    assert_eq!(calls(answer(sse(&whole, true)).await.unwrap()), expected);
}

#[tokio::test]
async fn tells_a_model_without_tools_from_a_bad_request() {
    let with_tools = || ModelRequest {
        tools: vec![ToolSpec {
            name: "t".into(),
            description: "d".into(),
            parameters: json!({"type": "object"}),
        }],
        ..hello()
    };
    let server = MockServer::start().await;
    let body = json!({"error": {"message": "registry/m does not support tools"}});
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(400).set_body_json(body))
        .mount(&server)
        .await;
    let open = |request| {
        let provider = provider(&server.uri(), "", None);
        async move { provider.stream_chat(request).await.err().unwrap() }
    };
    assert_eq!(open(with_tools()).await, ModelError::ToolsUnsupported);
    assert!(matches!(open(hello()).await, ModelError::Rejected { .. }));

    let off = provider(&server.uri(), "tools = false", None).wire_request(&with_tools());
    assert!(off.body.get("tools").is_none());
}

/// A local Ollama model may finish normally despite never emitting a final answer.
#[tokio::test]
async fn qwen_retries_only_a_reasoning_only_stop() {
    for (first, expected) in [
        (
            vec![
                json!({"choices":[{"delta":{"reasoning":"private"}}]}),
                finish("stop"),
            ],
            2,
        ),
        (vec![text("hello"), finish("stop")], 1),
        (
            vec![
                json!({"choices":[{"delta":{"reasoning":"private"}}]}),
                finish("length"),
            ],
            1,
        ),
        (vec![finish("stop")], 1),
    ] {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(move |req: &wiremock::Request| {
                let body: Value = req.body_json().unwrap();
                if body["reasoning_effort"] == "none" {
                    assert!(!body["messages"].to_string().contains("private"));
                    sse(&[text("hello"), finish("stop")], true)
                } else {
                    sse(&first, true)
                }
            })
            .expect(expected)
            .mount(&server)
            .await;
        let mut config: OpenAiConfig = toml::from_str(&format!(
            "base_url = '{}'\nmodel = 'qwen3.5:9b'",
            server.uri()
        ))
        .unwrap();
        config.tools = true;
        let model = OpenAiCompatible::new(config, None).unwrap();
        let events: Vec<_> = model.stream_chat(hello()).await.unwrap().collect().await;
        let events = events.into_iter().collect::<Result<Vec<_>, _>>().unwrap();
        assert_eq!(
            events
                .iter()
                .filter(|event| matches!(event, ModelEvent::Completed { .. }))
                .count(),
            1
        );
        if expected == 2 {
            assert!(
                events
                    .iter()
                    .any(|event| matches!(event,ModelEvent::TextDelta(text) if text == "hello"))
            );
        }
    }
}
