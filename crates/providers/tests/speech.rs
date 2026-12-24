use std::{path::Path, sync::Arc};

use loki_core::slots::Speaker;
use loki_providers::{SlotError, VoiceSetting, build_voice};
use serde_json::{Value, json};
use toml::Table;
use wiremock::{
    Mock, MockServer, ResponseTemplate,
    matchers::{body_partial_json, method, path},
};

fn build(table: &Table, data_dir: &Path) -> Result<Option<Arc<dyn Speaker>>, SlotError> {
    let setting = VoiceSetting {
        character: Some("低沉的聲音"),
        data_dir,
        secret: &|_| None,
    };
    build_voice(table, &setting)
}

fn table(base: &str) -> Table {
    format!(
        "kind = \"openai_compatible\"\nbase_url = \"{base}/v1\"\nmodel = \"m\"\nvoice = \"v\"\n\
         extra = {{ language = \"Chinese\", model = \"ignored\" }}"
    )
    .parse()
    .unwrap()
}

#[tokio::test]
async fn sends_the_sentence_and_the_services_own_settings() {
    let server = MockServer::start().await;
    let expected = json!({
        "model": "m", "voice": "v", "input": "你好。", "response_format": "wav", "language": "Chinese",
    });
    Mock::given(method("POST"))
        .and(path("/v1/audio/speech"))
        .and(body_partial_json(expected))
        .respond_with(ResponseTemplate::new(200).set_body_raw("sound", "audio/wav"))
        .mount(&server)
        .await;
    let voice = build(&table(&server.uri()), Path::new("unused"))
        .unwrap()
        .unwrap();
    let speech = voice.speak("你好。").await.unwrap();
    assert_eq!(speech.audio, b"sound");
    assert_eq!(speech.media_type, "audio/wav");
}

#[tokio::test]
async fn an_error_is_never_played_as_sound() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"error": "no such voice"})))
        .mount(&server)
        .await;
    let voice = build(&table(&server.uri()), Path::new("unused"))
        .unwrap()
        .unwrap();
    assert!(voice.speak("你好").await.is_err());
}

#[test]
fn a_voice_is_optional_and_mistakes_are_named() {
    let build = |text: &str| build(&text.parse().unwrap(), Path::new("unused"));
    assert!(build("").unwrap().is_none());
    assert!(build("kind = \"off\"").unwrap().is_none());
    let error = build("kind = \"openai_compatible\"\nbase_url = \"http://x\"\nmodel = \"m\"");
    let problem = error.err().unwrap().to_string();
    assert!(problem.contains("voice"), "{problem}");
}

#[tokio::test]
async fn a_described_voice_is_made_once_and_used_for_every_sentence() {
    let server = MockServer::start().await;
    let folder = tempfile::tempdir().unwrap();
    let answer = |sound: &str| ResponseTemplate::new(200).set_body_raw(sound, "audio/wav");
    // "clip" in base64.
    Mock::given(body_partial_json(json!({"speaker_ref_b64": "Y2xpcA=="})))
        .respond_with(answer("sentence"))
        .expect(3)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .respond_with(answer("clip"))
        .expect(1)
        .with_priority(9)
        .mount(&server)
        .await;
    let config = format!("kind = \"llama_cpp\"\nbase_url = \"{}/v1\"", server.uri());
    let config: Table = config.parse().unwrap();

    let voice = build(&config, folder.path()).unwrap().unwrap();
    let (one, two) = tokio::join!(voice.speak("（笑）一。"), voice.speak("二。"));
    assert_eq!(one.unwrap().audio, b"sentence");
    assert_eq!(two.unwrap().audio, b"sentence");
    // The next start reads the clip from disk.
    let again = build(&config, folder.path()).unwrap().unwrap();
    again.speak("三。").await.unwrap();

    let asked = server.received_requests().await.unwrap();
    let input = |place: usize| {
        let body: Value = asked[place].body_json().unwrap();
        body["input"].as_str().unwrap().to_owned()
    };
    assert!(input(0).starts_with("(低沉的聲音)"));
    assert!((1..4).all(|place| !input(place).starts_with(['(', '（'])));
}

#[test]
fn the_built_in_voice_needs_no_address() {
    let build = |text: &str| build(&text.parse().unwrap(), Path::new("unused"));
    let built = build("kind = \"built_in\"\nvoice = \"calm\"");
    // Offered on some computers only, and never fetched just by being set up.
    let is_offered = loki_helpers::Helper::for_this_computer(loki_helpers::Job::Voice).is_some();
    assert_eq!(built.is_ok(), is_offered);
    assert!(build("kind = \"built_in\"\nbase_url = \"http://a/v1\"").is_err());
}
