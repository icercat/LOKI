//! ChatGPT's service for Codex, played by a small server.

use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

use async_trait::async_trait;
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use futures::StreamExt;
use loki_core::slots::{
    FinishReason, Glimpse, ModelError, ModelEvent, ModelMessage, ModelProvider, ModelRequest,
    Onlooker, Recording, Role, ToolCall, ToolSpec, Transcriber,
};
use loki_protocol::Usage;
use loki_providers::{
    Backend, Codex, CodexConfig, CodexOnlooker, CodexState, CodexTranscriber, Login, LoginError,
    LoginSource,
};
use serde_json::{Value, json};
use wiremock::{
    Mock, MockServer, Request, ResponseTemplate,
    matchers::{header, method, path, query_param},
};

fn login(name: &str) -> Login {
    let claims = json!({
        "exp": 4_000_000_000_u64,
        "https://api.openai.com/auth": { "chatgpt_account_id": "acc" },
        "name": name,
    });
    let claims = URL_SAFE_NO_PAD.encode(claims.to_string());
    Login::new(format!("h.{claims}.s"), "9.8.7".into()).unwrap()
}

/// Gives "old" first, and "new" when asked to renew.
#[derive(Default)]
struct Source {
    asked: AtomicUsize,
}

#[async_trait]
impl LoginSource for Source {
    async fn login(&self, renew: bool) -> Result<Login, LoginError> {
        self.asked.fetch_add(1, Ordering::SeqCst);
        Ok(login(if renew { "new" } else { "old" }))
    }
}

struct SignedOut;

#[async_trait]
impl LoginSource for SignedOut {
    async fn login(&self, _: bool) -> Result<Login, LoginError> {
        Err(LoginError::SignedOut)
    }
}

fn backend(server: &MockServer) -> Backend {
    Backend::at(&server.uri(), Arc::new(Source::default())).unwrap()
}

fn codex(server: &MockServer) -> Codex {
    let config: CodexConfig = toml::from_str("model = \"m\"").unwrap();
    Codex::new(config, backend(server)).unwrap()
}

fn sse(events: &[Value]) -> ResponseTemplate {
    let body: String = events.iter().map(|e| format!("data: {e}\n\n")).collect();
    ResponseTemplate::new(200).set_body_raw(body, "text/event-stream")
}

fn done() -> Value {
    json!({"type": "response.completed", "response": {"usage": {"input_tokens": 9, "output_tokens": 2}}})
}

async fn serve(answer: ResponseTemplate) -> MockServer {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/codex/responses"))
        .respond_with(answer)
        .mount(&server)
        .await;
    server
}

async fn answer(response: ResponseTemplate) -> Result<Vec<ModelEvent>, ModelError> {
    let server = serve(response).await;
    let request = ModelRequest {
        messages: vec![ModelMessage::new(Role::User, "hi")],
        tools: Vec::new(),
    };
    let events: Vec<_> = codex(&server).stream_chat(request).await?.collect().await;
    events.into_iter().collect()
}

#[tokio::test]
async fn reads_thoughts_words_and_tools() {
    let events = answer(sse(&[
        json!({"type": "response.created"}),
        json!({"type": "response.reasoning_summary_text.delta", "delta": "hmm"}),
        json!({"type": "response.output_text.delta", "delta": "好"}),
        json!({"type": "response.output_item.done", "item": {
            "type": "function_call", "call_id": "c1", "name": "recall", "arguments": "{}"}}),
        done(),
    ]))
    .await
    .unwrap();
    assert_eq!(
        events,
        [
            ModelEvent::ReasoningDelta("hmm".into()),
            ModelEvent::TextDelta("好".into()),
            ModelEvent::ToolCall(ToolCall {
                id: "c1".into(),
                name: "recall".into(),
                arguments: "{}".into(),
            }),
            ModelEvent::Completed {
                finish: FinishReason::Stop,
                usage: Some(Usage {
                    prompt_tokens: 9,
                    output_tokens: 2
                }),
            },
        ]
    );
}

#[tokio::test]
async fn sends_a_conversation_in_its_own_form() {
    let server = serve(sse(&[done()])).await;
    let call = ToolCall {
        id: "c1".into(),
        name: "recall".into(),
        arguments: "not json".into(),
    };
    let request = ModelRequest {
        messages: vec![
            ModelMessage::new(Role::System, "You are Loki."),
            ModelMessage::new(Role::User, "hi"),
            ModelMessage {
                tool_calls: vec![call],
                ..ModelMessage::new(Role::Assistant, "")
            },
            ModelMessage {
                tool_call_id: Some("c1".into()),
                ..ModelMessage::new(Role::Tool, "nothing")
            },
        ],
        tools: vec![ToolSpec {
            name: "recall".into(),
            description: "d".into(),
            parameters: json!({"type": "object"}),
        }],
    };
    let codex = codex(&server);
    let shown = codex.wire_request(&request);
    let _: Vec<_> = codex.stream_chat(request).await.unwrap().collect().await;
    let sent = &server.received_requests().await.unwrap()[0];
    let body: Value = sent.body_json().unwrap();
    assert_eq!(body, shown.body);
    assert_eq!(body["instructions"], "You are Loki.");
    assert_eq!(body["store"], false);
    let kinds: Vec<_> = body["input"].as_array().unwrap().iter().collect();
    assert_eq!(kinds.len(), 3);
    assert_eq!(kinds[1]["type"], "function_call");
    assert_eq!(kinds[1]["arguments"], "{}");
    assert_eq!(kinds[2]["call_id"], "c1");
    assert_eq!(body["tools"][0]["name"], "recall");
    assert_eq!(sent.headers["originator"], "loki");
    assert_eq!(sent.headers["chatgpt-account-id"], "acc");
    // What is recorded for the user to read never holds the login.
    assert!(!shown.body.to_string().contains("acc"));
}

#[tokio::test]
async fn a_refused_login_is_renewed_once() {
    let server = MockServer::start().await;
    let old = format!("Bearer {}", login("old").token);
    Mock::given(header("authorization", old.as_str()))
        .respond_with(ResponseTemplate::new(401))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/codex/models"))
        .and(query_param("client_version", "9.8.7"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"models": [
            {"slug": "m", "visibility": "list"}, {"slug": "secret", "visibility": "hide"}]})))
        .mount(&server)
        .await;
    let source = Arc::new(Source::default());
    let backend = Backend::at(&server.uri(), source.clone()).unwrap();
    assert_eq!(backend.models().await.unwrap(), ["m"]);
    assert_eq!(backend.models().await.unwrap(), ["m"]);
    assert_eq!(source.asked.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn failures_say_what_happened() {
    let limited = ResponseTemplate::new(429)
        .set_body_json(json!({"error": {"type": "usage_limit_reached", "resets_in_seconds": 90}}));
    let Err(ModelError::RateLimited { retry_after }) = answer(limited).await else {
        panic!("not told as a limit");
    };
    assert_eq!(retry_after.unwrap().as_secs(), 90);
    let failed = json!({"type": "response.failed", "response": {"error": {"message": "too long"}}});
    assert_eq!(
        answer(sse(&[failed])).await.unwrap_err().to_string(),
        "too long"
    );
    assert!(matches!(
        answer(sse(&[])).await.unwrap_err(),
        ModelError::Interrupted { .. }
    ));
    assert!(matches!(
        answer(ResponseTemplate::new(403)).await,
        Err(ModelError::Rejected { status: 403, .. })
    ));
    // A login is never taken along to another address.
    let elsewhere = ResponseTemplate::new(302).insert_header("location", "http://127.0.0.1:9/");
    assert!(answer(elsewhere).await.is_err());

    let server = MockServer::start().await;
    let backend = Backend::at(&server.uri(), Arc::new(SignedOut)).unwrap();
    assert_eq!(backend.state().await, CodexState::SignedOut);
    assert_eq!(backend.models().await, Err(ModelError::Unauthorized));
}

#[tokio::test]
async fn writes_down_a_recording() {
    let server = MockServer::start().await;
    Mock::given(path("/transcribe"))
        .and(|request: &Request| {
            let body = String::from_utf8_lossy(&request.body);
            body.contains("filename=\"speech.wav\"") && body.contains("RIFF-sound")
        })
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"text": " 打开软件 "})))
        .mount(&server)
        .await;
    let ear = CodexTranscriber::new(backend(&server)).unwrap();
    let recording = Recording {
        audio: b"RIFF-sound".to_vec(),
        media_type: "audio/wav".into(),
    };
    assert_eq!(ear.transcribe(recording).await.unwrap(), "開啟軟體");
}

#[tokio::test]
async fn glances_at_a_picture() {
    let server = serve(sse(&[
        json!({"type": "response.output_text.delta", "delta": "8\n測試"}),
        json!({"type": "response.output_text.delta", "delta": "紅了"}),
        done(),
    ]))
    .await;
    let onlooker = CodexOnlooker::new(codex(&server), "You are Loki.");
    let glimpse = Glimpse {
        guide: None,
        lively: false,
        threshold: None,
        audience: None,
        commentary: Default::default(),
        game: false,
        game_title: String::new(),
        jpeg: vec![1, 2, 3],
        said: Vec::new(),
    };
    assert_eq!(
        onlooker.remark(&glimpse).await.unwrap().as_deref(),
        Some("測試紅了")
    );
    let sent: Value = server.received_requests().await.unwrap()[0]
        .body_json()
        .unwrap();
    assert_eq!(sent["input"][0]["content"][0]["type"], "input_image");
}
