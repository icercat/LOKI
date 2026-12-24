//! The real helpers, fetched and run. Gigabytes, so only when asked for:
//! `cargo test -p loki-providers --test built_in -- --ignored --nocapture`

use std::time::Instant;

use loki_core::slots::Recording;
use loki_helpers::{Helper, Job, Store, default_folder, running};
use loki_providers::{VoiceSetting, build_hearing, build_voice};

async fn install(job: Job) {
    let helper = Helper::for_this_computer(job).expect("offered here");
    let store = Store::new(default_folder().unwrap());
    let begun = Instant::now();
    store.install(&helper, |_| ()).await.unwrap();
    println!("{job:?}: {} bytes in {:?}", helper.bytes(), begun.elapsed());
}

/// Any page in a browser could use a helper that answers without the key.
async fn refuses_strangers(job: Job, path: &str) {
    let url = format!("{}{path}", running(job).unwrap().base_url());
    let request = reqwest::Client::new().post(url).bearer_auth("wrong");
    let status = request.body("{}").send().await.unwrap().status();
    println!("{job:?} with a wrong key: {status}");
    assert_eq!(status, 401);
}

#[tokio::test]
#[ignore = "downloads a model and runs it"]
async fn hears() {
    install(Job::Hearing).await;
    let table = "kind = \"built_in\"\nlanguage = \"en\"".parse().unwrap();
    let hearing = build_hearing(&table, &|_| None).unwrap().unwrap();
    let begun = Instant::now();
    hearing.warm_up().await;
    println!("ready in {:?}", begun.elapsed());
    refuses_strangers(Job::Hearing, "/audio/transcriptions").await;
    let path = std::env::var("LOKI_TEST_WAV").expect("a recording of \"good morning\"");
    let recording = Recording {
        audio: std::fs::read(path).unwrap(),
        media_type: "audio/wav".into(),
    };
    let begun = Instant::now();
    let text = hearing.transcribe(recording).await.unwrap();
    println!("heard \"{text}\" in {:?}", begun.elapsed());
    assert!(text.to_lowercase().contains("good morning"), "{text}");
}

#[tokio::test]
#[ignore = "downloads a model and runs it"]
async fn speaks() {
    install(Job::Voice).await;
    let folder = tempfile::tempdir().unwrap();
    let setting = VoiceSetting {
        character: None,
        data_dir: folder.path(),
        secret: &|_| None,
    };
    let table = "kind = \"built_in\"".parse().unwrap();
    let voice = build_voice(&table, &setting).unwrap().unwrap();
    let begun = Instant::now();
    voice.warm_up().await;
    println!("ready in {:?}", begun.elapsed());
    refuses_strangers(Job::Voice, "/audio/speech").await;
    let begun = Instant::now();
    let speech = voice.speak("早安。").await;
    println!("spoke in {:?}", begun.elapsed());
    assert!(speech.unwrap().audio.starts_with(b"RIFF"));
}
