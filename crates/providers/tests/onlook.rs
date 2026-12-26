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
        audience: None,
        commentary: Default::default(),
        game: false,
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
    assert!(content[1]["text"].as_str().unwrap().contains("測試過了"));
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
