use std::sync::Arc;

use loki_core::slots::{Recording, Transcriber};
use loki_providers::build_hearing;
use serde_json::json;
use wiremock::{
    Mock, MockServer, ResponseTemplate,
    matchers::{method, path},
};

fn build(text: &str) -> Result<Option<Arc<dyn Transcriber>>, String> {
    build_hearing(&text.parse().unwrap(), &|_| None).map_err(|error| error.to_string())
}

async fn heard(answer: ResponseTemplate, more: &str) -> (MockServer, Result<String, String>) {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/audio/transcriptions"))
        .respond_with(answer)
        .mount(&server)
        .await;
    let config = format!(
        "kind = \"openai_compatible\"\nbase_url = \"{}/v1\"\n{more}",
        server.uri()
    );
    let recording = Recording {
        audio: b"RIFF-sound".to_vec(),
        media_type: "audio/wav".into(),
    };
    let text = build(&config).unwrap().unwrap().transcribe(recording).await;
    (server, text.map_err(|error| error.to_string()))
}

fn says(text: &str) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(json!({ "text": text }))
}

#[tokio::test]
async fn sends_the_recording_and_writes_chinese_as_in_taiwan() {
    let (server, text) = heard(
        says(" 帮我打开这个软件，然后 check email。 "),
        "language = \"zh\"",
    )
    .await;
    assert_eq!(text.unwrap(), "幫我開啟這個軟體，然後 check email。");
    let asked = server.received_requests().await.unwrap();
    let body = String::from_utf8_lossy(&asked[0].body).into_owned();
    for part in [
        "filename=\"speech.wav\"",
        "RIFF-sound",
        "name=\"language\"",
        "zh",
    ] {
        assert!(body.contains(part), "{part} is missing");
    }
}

#[tokio::test]
async fn traditional_chinese_stays_as_it_is() {
    let line = "皇后在公里外的裡面乾杯，台灣的天氣很乾淨。";
    assert_eq!(heard(says(line), "").await.1.unwrap(), line);
    let japanese = "この国の写真";
    assert_eq!(heard(says(japanese), "").await.1.unwrap(), japanese);
    let plain = heard(says("软件"), "traditional = false").await;
    assert_eq!(plain.1.unwrap(), "软件");
}

#[tokio::test]
async fn silence_is_empty_and_a_failure_is_an_error() {
    assert_eq!(heard(says(""), "").await.1.unwrap(), "");
    assert!(heard(ResponseTemplate::new(500), "").await.1.is_err());
    assert!(
        heard(ResponseTemplate::new(200).set_body_string("<html>"), "")
            .await
            .1
            .is_err()
    );
}

#[test]
fn hearing_is_optional_and_mistakes_are_named() {
    assert!(build("").unwrap().is_none());
    assert!(build("kind = \"off\"").unwrap().is_none());
    assert!(
        build("kind = \"whisper\"")
            .err()
            .unwrap()
            .contains("whisper")
    );
}
