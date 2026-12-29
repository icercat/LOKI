//! The Messages API as services speak it, including what they refuse.

use futures::StreamExt;
use loki_core::slots::{
    FinishReason, Glimpse, ModelError, ModelEvent, ModelMessage, ModelProvider, ModelRequest, Role,
    ToolCall, ToolSpec,
};
use loki_protocol::Usage;
use loki_providers::{
    ANTHROPIC, AnthropicCompatible, AnthropicConfig, SideJob, build_eyes, build_onlooker,
    build_side_model, list_models,
};
use serde_json::{Value, json};
use wiremock::{
    Mock, MockServer, ResponseTemplate,
    matchers::{header, header_exists, method, path},
};

fn provider(base: &str, extra: &str, key: Option<&str>) -> AnthropicCompatible {
    let config: AnthropicConfig =
        toml::from_str(&format!("base_url = \"{base}\"\nmodel = \"m\"\n{extra}")).unwrap();
    AnthropicCompatible::new(config, key.map(str::to_owned)).unwrap()
}

fn body(request: &ModelRequest) -> Value {
    provider("http://x", "", None).wire_request(request).body
}

fn tool(name: &str) -> ToolSpec {
    ToolSpec {
        name: name.into(),
        description: "d".into(),
        parameters: json!({ "type": "object" }),
    }
}

fn call(arguments: &str) -> ToolCall {
    ToolCall {
        id: "toolu_1".into(),
        name: "time".into(),
        arguments: arguments.into(),
    }
}

fn thought() -> Value {
    json!([
        { "type": "thinking", "thinking": "", "signature": "sig" },
        { "type": "tool_use", "id": "toolu_1", "name": "time", "input": { "zone": "x" } },
    ])
}

/// A question, a call and its result.
fn working(original: Option<Value>) -> ModelRequest {
    ModelRequest {
        messages: vec![
            ModelMessage::new(Role::System, "You are Loki."),
            ModelMessage::new(Role::User, "hi"),
            ModelMessage {
                tool_calls: vec![call("{\"zone\":\"x\"}")],
                original,
                ..ModelMessage::new(Role::Assistant, "")
            },
            ModelMessage {
                tool_call_id: Some("toolu_1".into()),
                ..ModelMessage::new(Role::Tool, "noon")
            },
        ],
        tools: vec![tool("time")],
    }
}

fn hello() -> ModelRequest {
    ModelRequest {
        messages: vec![ModelMessage::new(Role::User, "hi")],
        tools: Vec::new(),
    }
}

fn sse(events: &[Value]) -> ResponseTemplate {
    let lines = events.iter().map(|event| {
        let name = event["type"].as_str().unwrap();
        format!("event: {name}\ndata: {event}\n\n")
    });
    ResponseTemplate::new(200).set_body_raw(lines.collect::<String>(), "text/event-stream")
}

fn start(index: usize, block: Value) -> Value {
    json!({ "type": "content_block_start", "index": index, "content_block": block })
}

fn delta(index: usize, delta: Value) -> Value {
    json!({ "type": "content_block_delta", "index": index, "delta": delta })
}

fn ending(reason: &str) -> [Value; 2] {
    [
        json!({ "type": "message_delta", "delta": { "stop_reason": reason },
                "usage": { "output_tokens": 7 } }),
        json!({ "type": "message_stop" }),
    ]
}

fn said(text: &str) -> ResponseTemplate {
    let [end, stop] = ending("end_turn");
    sse(&[
        start(0, json!({ "type": "text", "text": "" })),
        delta(0, json!({ "type": "text_delta", "text": text })),
        end,
        stop,
    ])
}

async fn read(
    provider: &AnthropicCompatible,
    request: ModelRequest,
) -> Result<Vec<ModelEvent>, ModelError> {
    let events: Vec<_> = provider.stream_chat(request).await?.collect().await;
    events.into_iter().collect()
}

async fn answer(response: ResponseTemplate) -> Result<Vec<ModelEvent>, ModelError> {
    let server = MockServer::start().await;
    Mock::given(path("/v1/messages"))
        .respond_with(response)
        .mount(&server)
        .await;
    read(&provider(&server.uri(), "", None), hello()).await
}

#[tokio::test]
async fn reads_thinking_text_and_every_kind_of_input() {
    let [end, stop] = ending("max_tokens");
    let events = answer(sse(&[
        json!({ "type": "message_start", "message": { "usage": {
            "input_tokens": 5, "cache_read_input_tokens": 100,
            "cache_creation_input_tokens": 20, "output_tokens": 1 } } }),
        start(
            0,
            json!({ "type": "thinking", "thinking": "", "signature": "" }),
        ),
        json!({ "type": "ping" }),
        delta(0, json!({ "type": "thinking_delta", "thinking": "hmm" })),
        delta(0, json!({ "type": "signature_delta", "signature": "sig" })),
        json!({ "type": "content_block_stop", "index": 0 }),
        start(1, json!({ "type": "text", "text": "" })),
        delta(1, json!({ "type": "text_delta", "text": "你好" })),
        json!({ "type": "something_new" }),
        end,
        stop,
    ]))
    .await
    .unwrap();
    assert_eq!(
        events,
        [
            ModelEvent::ReasoningDelta("hmm".into()),
            ModelEvent::TextDelta("你好".into()),
            ModelEvent::Completed {
                finish: FinishReason::Length,
                usage: Some(Usage {
                    prompt_tokens: 125,
                    output_tokens: 7
                }),
            },
        ]
    );
}

#[tokio::test]
async fn a_call_comes_whole_with_the_message_it_was_made_in() {
    let [end, stop] = ending("tool_use");
    let events = answer(sse(&[
        start(
            0,
            json!({ "type": "thinking", "thinking": "", "signature": "" }),
        ),
        delta(0, json!({ "type": "thinking_delta", "thinking": "" })),
        delta(0, json!({ "type": "signature_delta", "signature": "sig" })),
        start(
            1,
            json!({ "type": "tool_use", "id": "toolu_1", "name": "time", "input": {} }),
        ),
        delta(1, json!({ "type": "input_json_delta", "partial_json": "" })),
        delta(
            1,
            json!({ "type": "input_json_delta", "partial_json": "{\"zone\":" }),
        ),
        delta(
            1,
            json!({ "type": "input_json_delta", "partial_json": "\"x\"}" }),
        ),
        end,
        stop,
    ]))
    .await
    .unwrap();
    assert_eq!(events[0], ModelEvent::ToolCall(call("{\"zone\":\"x\"}")));
    assert_eq!(events[1], ModelEvent::Original(thought()));
    assert!(matches!(events[2], ModelEvent::Completed { .. }));
}

#[tokio::test]
async fn a_broken_stream_says_so() {
    let begun = start(0, json!({ "type": "text", "text": "a" }));
    let cut = answer(sse(std::slice::from_ref(&begun))).await.unwrap_err();
    assert!(matches!(cut, ModelError::Interrupted { .. }));
    let overloaded = json!({ "type": "error", "error": { "message": "Overloaded" } });
    let error = answer(sse(&[begun, overloaded])).await.unwrap_err();
    assert_eq!(error.to_string(), "Overloaded");
    let stray = delta(3, json!({ "type": "text_delta", "text": "a" }));
    let error = answer(sse(&[stray])).await.unwrap_err();
    assert!(matches!(error, ModelError::InvalidResponse { .. }));
}

#[test]
fn a_conversation_takes_the_form_the_api_wants() {
    let sent = body(&working(None));
    assert_eq!(sent["system"], "You are Loki.");
    assert_eq!(sent["max_tokens"], 8_192);
    assert!(sent.get("temperature").is_none() && sent.get("tool_choice").is_none());
    assert_eq!(
        sent["tools"],
        json!([{ "name": "time", "description": "d", "input_schema": { "type": "object" } }])
    );
    assert_eq!(
        sent["messages"],
        json!([
            { "role": "user", "content": [{ "type": "text", "text": "hi" }] },
            { "role": "assistant", "content": [
                { "type": "tool_use", "id": "toolu_1", "name": "time", "input": { "zone": "x" } },
            ] },
            { "role": "user", "content": [
                { "type": "tool_result", "tool_use_id": "toolu_1", "content": "noon",
                  "cache_control": { "type": "ephemeral" } },
            ] },
        ])
    );
}

#[test]
fn what_the_user_adds_meanwhile_joins_the_results() {
    let mut request = working(None);
    request
        .messages
        .push(ModelMessage::new(Role::User, "faster"));
    let sent = body(&request);
    assert_eq!(sent["messages"].as_array().unwrap().len(), 3);
    assert_eq!(sent["messages"][2]["content"][1]["text"], "faster");
}

#[test]
fn broken_arguments_do_not_spoil_the_history() {
    let mut request = working(None);
    request.messages[2].tool_calls = vec![call("{\"zone\":")];
    let sent = body(&request);
    assert_eq!(sent["messages"][1]["content"][0]["input"], json!({}));
}

#[test]
fn thinking_goes_back_only_with_the_tools_it_was_thought_with() {
    let mut request = working(Some(thought()));
    assert_eq!(body(&request)["messages"][1]["content"], thought());
    request.tools.clear();
    let sent = body(&request);
    assert_eq!(sent["messages"][1]["content"][0]["type"], "tool_use");
    assert_eq!(sent["tools"][0]["name"], "time");
    assert_eq!(sent["tool_choice"], json!({ "type": "none" }));
}

#[tokio::test]
async fn refused_thinking_is_left_out_and_asked_again() {
    let server = MockServer::start().await;
    let refusal = "messages.1.content.0: thinking block is bound to a different conversation";
    Mock::given(path("/v1/messages"))
        .respond_with(ResponseTemplate::new(400).set_body_string(refusal))
        .up_to_n_times(1)
        .mount(&server)
        .await;
    Mock::given(path("/v1/messages"))
        .respond_with(said("ok"))
        .mount(&server)
        .await;
    let events = read(&provider(&server.uri(), "", None), working(Some(thought())))
        .await
        .unwrap();
    assert_eq!(events[0], ModelEvent::TextDelta("ok".into()));
    let asked = server.received_requests().await.unwrap();
    let second: Value = asked[1].body_json().unwrap();
    assert_eq!(second["messages"][1]["content"][0]["type"], "tool_use");
}

#[tokio::test]
async fn a_key_goes_in_one_header_and_the_older_one_is_remembered() {
    let server = MockServer::start().await;
    Mock::given(header("x-api-key", "k"))
        .respond_with(said("ok"))
        .mount(&server)
        .await;
    Mock::given(header("authorization", "Bearer k"))
        .and(header_exists("anthropic-version"))
        .respond_with(ResponseTemplate::new(401))
        .mount(&server)
        .await;
    let provider = provider(&format!("{}/v1/", server.uri()), "", Some("k"));
    for _ in 0..2 {
        read(&provider, hello()).await.unwrap();
    }
    let asked = server.received_requests().await.unwrap();
    assert_eq!(asked.len(), 3);
    for request in &asked {
        assert_eq!(request.url.path(), "/v1/messages");
        let has = |name: &str| request.headers.contains_key(name);
        assert!(has("authorization") != has("x-api-key"));
    }
}

#[tokio::test]
async fn a_key_never_follows_to_where_the_service_points() {
    let elsewhere = MockServer::start().await;
    let server = MockServer::start().await;
    Mock::given(header("authorization", "Bearer k"))
        .respond_with(ResponseTemplate::new(401))
        .mount(&server)
        .await;
    Mock::given(header("x-api-key", "k"))
        .respond_with(
            ResponseTemplate::new(307).insert_header("location", elsewhere.uri().as_str()),
        )
        .mount(&server)
        .await;
    let error = read(&provider(&server.uri(), "", Some("k")), hello())
        .await
        .unwrap_err();
    assert!(matches!(error, ModelError::Rejected { status: 307, .. }));
    assert!(elsewhere.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn what_cannot_go_back_as_it_was_does_not() {
    let reply = |reason: &str| {
        let [end, stop] = ending(reason);
        sse(&[
            start(
                0,
                json!({ "type": "thinking", "thinking": "", "signature": "s" }),
            ),
            start(
                1,
                json!({ "type": "tool_use", "name": "time", "input": {} }),
            ),
            end,
            stop,
        ])
    };
    let whole = answer(reply("tool_use")).await.unwrap();
    let ModelEvent::Original(original) = &whole[1] else {
        panic!("the message is missing");
    };
    assert_eq!(original[1]["id"], "call_1");
    let cut = answer(reply("max_tokens")).await.unwrap();
    let is_original = |event: &ModelEvent| matches!(event, ModelEvent::Original(_));
    assert!(!cut.iter().any(is_original));
}

#[tokio::test]
async fn a_wrong_key_and_missing_tools_are_told_apart() {
    let refused = answer(ResponseTemplate::new(401)).await.unwrap_err();
    assert_eq!(refused, ModelError::Unauthorized);
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(400).set_body_string("m does not support tools"))
        .mount(&server)
        .await;
    let error = read(&provider(&server.uri(), "", None), working(None))
        .await
        .unwrap_err();
    assert_eq!(error, ModelError::ToolsUnsupported);
}

#[tokio::test]
async fn lists_models_and_does_without_a_list() {
    let server = MockServer::start().await;
    let missing = provider(&server.uri(), "", None).health().await.unwrap();
    assert_eq!(missing.model_available, None);
    Mock::given(path("/v1/models"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "data": [{ "id": "m" }] })))
        .mount(&server)
        .await;
    let listed = list_models(ANTHROPIC, &server.uri(), Some("k")).await;
    assert_eq!(listed.unwrap(), ["m"]);
    let found = provider(&server.uri(), "", None).health().await.unwrap();
    assert_eq!(found.model_available, Some(true));
}

#[tokio::test]
async fn looks_at_pictures_and_does_side_jobs() {
    let server = MockServer::start().await;
    let said = json!({ "content": [
        { "type": "thinking", "thinking": "hmm", "signature": "s" },
        { "type": "text", "text": "8\n測試過了" },
    ] });
    Mock::given(path("/v1/messages"))
        .respond_with(ResponseTemplate::new(200).set_body_json(said))
        .mount(&server)
        .await;
    let table = format!(
        "kind = \"anthropic_compatible\"\nbase_url = \"{}\"\nmodel = \"m\"",
        server.uri()
    )
    .parse()
    .unwrap();
    let onlooker = build_onlooker(&table, "", "You are Nut.", &|_| None)
        .unwrap()
        .unwrap();
    let glimpse = Glimpse {
        guide: None,
        lively: false,
        threshold: None,
        audience: None,
        commentary: Default::default(),
        game: false,
        game_title: String::new(),
        jpeg: b"clip".to_vec(),
        said: Vec::new(),
    };
    let remark = onlooker.remark(&glimpse).await.unwrap();
    assert_eq!(remark.as_deref(), Some("測試過了"));
    let eyes = build_eyes(&table, &|_| None).unwrap().unwrap();
    assert_eq!(eyes.look(b"clip", "?").await.unwrap(), "8\n測試過了");
    let asked: Value = server.received_requests().await.unwrap()[0]
        .body_json()
        .unwrap();
    assert_eq!(
        asked["messages"][0]["content"][0]["source"],
        json!({ "type": "base64", "media_type": "image/jpeg", "data": "Y2xpcA==" })
    );

    let job = SideJob {
        slot: "dream",
        model: "small",
        max_output_tokens: 100,
    };
    let side = build_side_model(&table, job, &|_| None).unwrap().unwrap();
    assert_eq!(side.descriptor().model, "small");
    // Room for the thinking comes on top.
    assert_eq!(side.descriptor().max_output_tokens, 8_192);
}
