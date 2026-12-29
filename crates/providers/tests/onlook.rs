use loki_core::slots::{Glimpse, ModelError};
use loki_providers::build_onlooker;
use serde_json::json;
use toml::Table;
use wiremock::{Mock, MockServer, ResponseTemplate, matchers::body_partial_json, matchers::path};

fn table(base: &str) -> Table {
    format!("kind = \"openai_compatible\"\nbase_url = \"{base}/v1\"\nmodel = \"chat\"")
        .parse()
        .unwrap()
}

fn glimpse(said: &[&str]) -> Glimpse {
    Glimpse {
        guide: None,
        lively: false,
        threshold: None,
        audience: None,
        commentary: Default::default(),
        game: false,
        game_title: String::new(),
        jpeg: b"clip".to_vec(),
        said: said.iter().map(ToString::to_string).collect(),
    }
}

fn answer(text: &str) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(json!({
        "choices": [{ "message": { "role": "assistant", "content": text } }]
    }))
}

#[tokio::test]
async fn sends_the_picture_to_the_named_model_and_never_repeats_itself() {
    let server = MockServer::start().await;
    Mock::given(path("/v1/chat/completions"))
        .and(body_partial_json(json!({ "model": "eyes" })))
        .respond_with(answer("8\n測試過了"))
        .mount(&server)
        .await;
    let onlooker = build_onlooker(&table(&server.uri()), "eyes", "You are Nut.", &|_| None)
        .unwrap()
        .unwrap();
    let said = onlooker.remark(&glimpse(&[])).await.unwrap();
    assert_eq!(said.as_deref(), Some("測試過了"));
    assert_eq!(onlooker.remark(&glimpse(&["測試過了"])).await, Ok(None));

    let asked = &server.received_requests().await.unwrap()[1];
    let body: serde_json::Value = asked.body_json().unwrap();
    let system = body["messages"][0]["content"].as_str().unwrap();
    assert!(system.starts_with("You are Nut."));
    let content = &body["messages"][1]["content"];
    assert_eq!(
        content[0]["image_url"]["url"],
        "data:image/jpeg;base64,Y2xpcA=="
    );
    assert!(!content[1]["text"].as_str().unwrap().contains("測試過了"));
}

#[tokio::test]
async fn each_remark_uses_only_the_current_picture_even_with_a_legacy_client() {
    let server = MockServer::start().await;
    Mock::given(path("/v1/chat/completions"))
        .respond_with(answer("8\n來看看下一步"))
        .mount(&server)
        .await;
    let eyes = build_onlooker(&table(&server.uri()), "", "", &|_| None)
        .unwrap()
        .unwrap();
    let old = glimpse(&[]);
    let mut current = glimpse(&["D 槽只剩 150 GB", "上次的私人訊息"]);
    current.jpeg = b"game".to_vec();
    eyes.observe(&old).await.unwrap();
    eyes.observe(&current).await.unwrap();
    let requests = server.received_requests().await.unwrap();
    assert_eq!(requests.len(), 2);
    let body: serde_json::Value = requests[1].body_json().unwrap();
    let sent = body.to_string();
    assert!(!sent.contains("150 GB"));
    assert!(!sent.contains("上次的私人訊息"));
    assert!(!sent.contains("Y2xpcA=="));
    assert_eq!(
        body["messages"][1]["content"][0]["image_url"]["url"],
        "data:image/jpeg;base64,Z2FtZQ=="
    );
}

#[tokio::test]
async fn a_model_without_eyes_says_so() {
    let server = MockServer::start().await;
    Mock::given(path("/v1/chat/completions"))
        .respond_with(ResponseTemplate::new(400).set_body_string("no images"))
        .mount(&server)
        .await;
    let onlooker = build_onlooker(&table(&server.uri()), "", "", &|_| None)
        .unwrap()
        .unwrap();
    assert!(matches!(
        onlooker.remark(&glimpse(&[])).await,
        Err(ModelError::Rejected { status: 400, .. })
    ));
    let scripted: Table = "kind = \"scripted\"".parse().unwrap();
    assert!(
        build_onlooker(&scripted, "", "", &|_| None)
            .unwrap()
            .is_none()
    );
}

#[tokio::test]
async fn a_direct_look_is_not_scored_or_deduplicated() {
    let server = MockServer::start().await;
    Mock::given(path("/v1/chat/completions"))
        .and(body_partial_json(json!({ "model": "eyes" })))
        .respond_with(answer(
            "<think>private</think>設定頁選中了「看螢幕」，間隔是五分鐘。",
        ))
        .mount(&server)
        .await;
    let eyes = build_onlooker(&table(&server.uri()), "eyes", "", &|_| None)
        .unwrap()
        .unwrap();
    for _ in 0..2 {
        assert_eq!(
            eyes.describe_screen(b"clip")
                .await
                .unwrap()
                .remark
                .as_deref(),
            Some("設定頁選中了「看螢幕」，間隔是五分鐘。")
        );
    }
    let requests = server.received_requests().await.unwrap();
    assert_eq!(requests.len(), 2);
    let body: serde_json::Value = requests[0].body_json().unwrap();
    assert!(
        !body["messages"][0]["content"]
            .as_str()
            .unwrap()
            .contains("0 to 10")
    );
    assert!(
        body["messages"][1]["content"][1]["text"]
            .as_str()
            .unwrap()
            .contains("具體")
    );
}

#[tokio::test]
async fn a_thinking_only_response_does_not_leak_or_turn_into_silence() {
    let server = MockServer::start().await;
    Mock::given(path("/v1/chat/completions"))
        .respond_with(answer("<think>hidden"))
        .mount(&server)
        .await;
    let eyes = build_onlooker(&table(&server.uri()), "eyes", "", &|_| None)
        .unwrap()
        .unwrap();
    let report = eyes.describe_screen(b"clip").await.unwrap();
    assert!(report.remark.is_none());
    assert_eq!(
        report.decision,
        loki_core::slots::ScreenDecision::ThinkingOnly
    );
}

#[tokio::test]
async fn explains_each_silent_response_without_returning_the_filtered_text() {
    use loki_core::slots::ScreenDecision as D;
    for (reply, expected, score) in [
        ("", D::Empty, None),
        ("hello", D::InvalidFormat, None),
        ("3\nprivate", D::BelowThreshold, Some(3)),
        ("9\nprivate", D::Duplicate, Some(9)),
        ("<think>private</think>", D::ThinkingOnly, None),
    ] {
        let server = MockServer::start().await;
        Mock::given(path("/v1/chat/completions"))
            .respond_with(answer(reply))
            .mount(&server)
            .await;
        let eyes = build_onlooker(&table(&server.uri()), "eyes", "", &|_| None)
            .unwrap()
            .unwrap();
        let report = eyes.observe(&glimpse(&["private"])).await.unwrap();
        assert_eq!(report.decision, expected);
        assert_eq!(report.score, score);
        assert_eq!(report.threshold, Some(7));
        assert!(!json!(report).to_string().contains("private"));
    }
}
