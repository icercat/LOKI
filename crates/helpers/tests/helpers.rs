//! A helper from its download to its end, with a small one made up here.

use std::{
    io::{Cursor, Write},
    sync::Mutex,
};

use loki_helpers::{Helper, HelperError, Job, Place, Source, Store};
use sha2::{Digest, Sha256};
use wiremock::{Mock, MockServer, ResponseTemplate, matchers::path};

const MODEL: &[u8] = b"a model of many bytes";

fn hash(bytes: &[u8]) -> &'static str {
    let hash: String = Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    hash.leak()
}

fn zipped(name: &str, content: &[u8]) -> Vec<u8> {
    let mut archive = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default().unix_permissions(0o755);
    archive.start_file(name, options).unwrap();
    archive.write_all(content).unwrap();
    archive.finish().unwrap().into_inner()
}

fn helper(server: &MockServer, archive: &[u8]) -> Helper {
    let source = |name: &str, bytes: &[u8], place| Source {
        url: format!("{}/{name}", server.uri()),
        sha256: hash(bytes),
        bytes: bytes.len() as u64,
        place,
    };
    Helper {
        job: Job::Voice,
        sources: vec![
            source("engine.zip", archive, Place::Folder("engine")),
            source("model.gguf", MODEL, Place::File("model.gguf")),
        ],
        folder: "engine",
        program: "engine",
        arguments: &["{model.gguf}"],
        key_name: "ENGINE_KEY",
        vram_mb: 0,
    }
}

async fn serve(server: &MockServer, name: &str, answer: ResponseTemplate) {
    Mock::given(path(format!("/{name}")))
        .respond_with(answer)
        .mount(server)
        .await;
}

#[tokio::test]
async fn fetches_unpacks_and_takes_away_again() {
    let name = format!("inside/engine{}", std::env::consts::EXE_SUFFIX);
    let archive = zipped(&name, b"program");
    let server = MockServer::start().await;
    serve(
        &server,
        "engine.zip",
        ResponseTemplate::new(200).set_body_bytes(archive.clone()),
    )
    .await;
    serve(
        &server,
        "model.gguf",
        ResponseTemplate::new(200).set_body_bytes(MODEL),
    )
    .await;
    let folder = tempfile::tempdir().unwrap();
    let store = Store::new(folder.path().join("helpers"));
    let helper = helper(&server, &archive);
    assert!(!store.is_installed(&helper));

    let seen = Mutex::new(Vec::new());
    let note = |here| seen.lock().unwrap().push(here);
    store.install(&helper, note).await.unwrap();
    assert!(store.is_installed(&helper));
    assert_eq!(seen.lock().unwrap().last(), Some(&helper.bytes()));
    assert!(seen.lock().unwrap().is_sorted());
    assert!(store.program(&helper).unwrap().is_file());

    // What is here is not fetched again.
    store.install(&helper, |_| ()).await.unwrap();
    assert_eq!(server.received_requests().await.unwrap().len(), 2);

    // Nor what an earlier version fetched, which named its receipts otherwise.
    for source in &helper.sources {
        let (Place::File(place) | Place::Folder(place)) = &source.place;
        let hash = &source.sha256[..16];
        let receipt = |name: String| store.folder().join(name);
        std::fs::rename(
            receipt(format!("{hash}-{place}.done")),
            receipt(format!("{hash}.done")),
        )
        .unwrap();
    }
    assert!(store.is_installed(&helper));

    store.remove(&helper).await.unwrap();
    assert!(!store.is_installed(&helper));
    assert_eq!(store.bytes_here(&helper), 0);
    store.remove(&helper).await.unwrap();
}

#[tokio::test]
async fn goes_on_where_it_stopped_and_refuses_what_was_changed() {
    let archive = zipped("engine", b"program");
    let server = MockServer::start().await;
    serve(
        &server,
        "engine.zip",
        ResponseTemplate::new(200).set_body_bytes(archive.clone()),
    )
    .await;
    let rest = ResponseTemplate::new(206).set_body_bytes(&MODEL[8..]);
    Mock::given(path("/model.gguf"))
        .and(wiremock::matchers::header("range", "bytes=8-"))
        .respond_with(rest)
        .expect(1)
        .mount(&server)
        .await;
    let folder = tempfile::tempdir().unwrap();
    let store = Store::new(folder.path().to_owned());
    let good = helper(&server, &archive);
    let part = folder
        .path()
        .join("downloads")
        .join(format!("{}-model.gguf.part", &hash(MODEL)[..16]));
    std::fs::create_dir_all(part.parent().unwrap()).unwrap();
    std::fs::write(&part, &MODEL[..8]).unwrap();
    store.install(&good, |_| ()).await.unwrap();
    assert_eq!(
        std::fs::read(folder.path().join("model.gguf")).unwrap(),
        MODEL
    );

    let mut changed = good.clone();
    changed.sources[0].sha256 = hash(b"something else");
    let error = store.install(&changed, |_| ()).await.unwrap_err();
    assert!(matches!(error, HelperError::Damaged(_)), "{error}");
    assert!(!store.is_installed(&changed));
}

#[cfg(unix)]
#[tokio::test]
async fn runs_until_it_is_let_go_of() {
    use loki_helpers::Running;

    // Answers like the real ones, and writes down its own number.
    let script = br#"#!/bin/sh
echo $$ > "$1.pid"
[ -n "$ENGINE_KEY" ] || exit 1
exec python3 -c '
import http.server, sys
class Answer(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        self.send_response(200); self.end_headers()
http.server.HTTPServer(("127.0.0.1", int(sys.argv[1])), Answer).serve_forever()' "$5"
"#;
    let archive = zipped("engine", script);
    let server = MockServer::start().await;
    serve(
        &server,
        "engine.zip",
        ResponseTemplate::new(200).set_body_bytes(archive.clone()),
    )
    .await;
    serve(
        &server,
        "model.gguf",
        ResponseTemplate::new(200).set_body_bytes(MODEL),
    )
    .await;
    let folder = tempfile::tempdir().unwrap();
    let store = Store::new(folder.path().to_owned());
    let helper = helper(&server, &archive);
    let running = Running::new(helper.clone(), store.clone()).unwrap();
    assert!(matches!(running.ready().await, Err(HelperError::Missing)));

    store.install(&helper, |_| ()).await.unwrap();
    running.ready().await.unwrap();
    let number = || std::fs::read_to_string(folder.path().join("model.gguf.pid")).unwrap();
    let is_alive = |number: &str| {
        let asked = std::process::Command::new("kill")
            .args(["-0", number.trim()])
            .output();
        asked.unwrap().status.success()
    };
    let first = number();
    assert!(is_alive(&first));
    running.ready().await.unwrap();
    assert_eq!(number(), first);

    running.stop().await;
    assert!(!is_alive(&first));
    running.ready().await.unwrap();
    let second = number();
    assert_ne!(first, second);
    drop(running);
    for _ in 0..50 {
        if !is_alive(&second) {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    panic!("it outlived its user");
}

#[cfg(unix)]
#[tokio::test]
async fn says_why_it_did_not_start() {
    let archive = zipped("engine", b"#!/bin/sh\necho no such card\nexit 1\n");
    let server = MockServer::start().await;
    serve(
        &server,
        "engine.zip",
        ResponseTemplate::new(200).set_body_bytes(archive.clone()),
    )
    .await;
    serve(
        &server,
        "model.gguf",
        ResponseTemplate::new(200).set_body_bytes(MODEL),
    )
    .await;
    let folder = tempfile::tempdir().unwrap();
    let store = Store::new(folder.path().to_owned());
    let helper = helper(&server, &archive);
    store.install(&helper, |_| ()).await.unwrap();
    let running = loki_helpers::Running::new(helper, store).unwrap();
    let error = running.ready().await.unwrap_err().to_string();
    assert!(error.contains("no such card"), "{error}");
}

#[tokio::test]
async fn two_programs_do_not_work_on_the_same_files() {
    let archive = zipped("engine", b"program");
    let server = MockServer::start().await;
    let slow = std::time::Duration::from_millis(300);
    for (name, bytes) in [("engine.zip", archive.as_slice()), ("model.gguf", MODEL)] {
        let answer = ResponseTemplate::new(200).set_body_bytes(bytes);
        serve(&server, name, answer.set_delay(slow)).await;
    }
    let folder = tempfile::tempdir().unwrap();
    let (one, two) = (
        Store::new(folder.path().to_owned()),
        Store::new(folder.path().to_owned()),
    );
    let helper = helper(&server, &archive);
    let (first, second) = tokio::join!(one.install(&helper, |_| ()), two.install(&helper, |_| ()));
    first.unwrap();
    second.unwrap();
    // The second one waited and found everything there.
    assert_eq!(server.received_requests().await.unwrap().len(), 2);
}
