//! A real host on a random port, a real socket, a temporary data folder.

use std::path::Path;

use futures::{SinkExt, StreamExt};
use loki_server::{Host, HostConfig, HostError, HostOptions};
use serde_json::{Value, json};
use tempfile::TempDir;
use tokio::net::TcpStream;
use tokio_tungstenite::{
    MaybeTlsStream, WebSocketStream, connect_async,
    tungstenite::{Message, client::IntoClientRequest},
};

const OWNER: &str = "owner-token";

/// The same tests run on PostgreSQL when `LOKI_TEST_DATABASE_URL` is set, in a
/// schema named after the folder so that a restart finds its data again.
fn choose_storage(folder: &Path) {
    if std::env::var("LOKI_TEST_DATABASE_URL").is_err() {
        return;
    }
    HostConfig::load(folder).unwrap();
    let name = folder.file_name().unwrap().to_string_lossy().to_lowercase();
    let postgres = format!(
        "kind = \"postgres\"\nurl_env = \"LOKI_TEST_DATABASE_URL\"\nschema = \"test_{}\"",
        name.trim_start_matches('.')
    );
    let path = HostConfig::path(folder);
    let text = std::fs::read_to_string(&path).unwrap();
    std::fs::write(&path, text.replace("kind = \"sqlite\"", &postgres)).unwrap();
}

async fn start(folder: &Path) -> Result<Host, HostError> {
    start_on(folder, "127.0.0.1:0").await
}

async fn start_on(folder: &Path, listen: &str) -> Result<Host, HostError> {
    start_with_owner(folder, listen, Some(OWNER.into())).await
}

async fn start_with_owner(
    folder: &Path,
    listen: &str,
    owner_token: Option<String>,
) -> Result<Host, HostError> {
    choose_storage(folder);
    Host::start(HostOptions {
        data_dir: folder.to_owned(),
        listen: Some(listen.parse().unwrap()),
        owner_token,
        allowed_origins: Vec::new(),
        personality: None,
    })
    .await
}

struct Client {
    socket: WebSocketStream<MaybeTlsStream<TcpStream>>,
    skipped: Vec<Value>,
}

impl Client {
    async fn raw(host: &Host) -> Self {
        let url = format!("ws://{}/v1/ws", host.address());
        let (socket, _) = connect_async(url).await.unwrap();
        Self {
            socket,
            skipped: Vec::new(),
        }
    }

    async fn connect(host: &Host, token: &str) -> (Self, Value) {
        let mut client = Self::raw(host).await;
        let hello = json!({"token": token, "device_name": "test"});
        let answer = client.ask("hello", hello).await;
        (client, answer)
    }

    async fn send(&mut self, value: &Value) {
        self.socket
            .send(Message::Text(value.to_string().into()))
            .await
            .unwrap();
    }

    async fn next(&mut self) -> Option<Value> {
        loop {
            match self.socket.next().await? {
                Ok(Message::Text(text)) => return serde_json::from_str(&text).ok(),
                Ok(Message::Close(_)) | Err(_) => return None,
                Ok(_) => {}
            }
        }
    }

    async fn ask(&mut self, kind: &str, data: Value) -> Value {
        let id = format!("{kind}-{}", self.skipped.len());
        let mut message = json!({"v": 1, "request_id": id, "type": kind});
        if !data.is_null() {
            message["data"] = data;
        }
        self.send(&message).await;
        loop {
            let answer = self.next().await.expect("an answer");
            if answer.get("request_id") == Some(&json!(id)) || answer["type"] == "error" {
                return answer;
            }
            self.skipped.push(answer);
        }
    }

    async fn finished(&mut self, turn: &str) -> Value {
        loop {
            let message = self.next().await.expect("the turn to finish");
            let data = &message["data"]["turn"];
            if message["type"] == "turn.status"
                && data["id"] == turn
                && !data["finished_at"].is_null()
            {
                return data.clone();
            }
        }
    }

    async fn new_conversation(&mut self) -> String {
        let answer = self.ask("conversation.create", Value::Null).await;
        let id = answer["data"]["conversation"]["id"]
            .as_str()
            .unwrap()
            .to_owned();
        self.ask("conversation.open", json!({"id": id})).await;
        id
    }

    async fn say(&mut self, conversation: &str, turn: &str, text: &str) -> Value {
        self.ask(
            "turn.start",
            json!({"turn_id": turn, "conversation_id": conversation, "text": text}),
        )
        .await
    }
}

#[tokio::test]
async fn stress_test_uses_only_the_managed_host_and_never_grants_a_new_role() {
    let folder = TempDir::new().unwrap();
    let path = folder.path();
    choose_storage(path);
    let store = loki_server::open_configured_store(path).await.unwrap();
    let (device, token) = store.add_device("manager").await.unwrap();
    let (_, other) = store.add_device("guest").await.unwrap();
    drop(store);
    loki_server::set_setting(path, "server.settings_device", &device.id).unwrap();
    let host = start_with_owner(path, "127.0.0.1:0", Some(OWNER.into()))
        .await
        .unwrap();
    let (mut guest, _) = Client::connect(&host, &other).await;
    let (mut admin, _) = Client::connect(&host, &token).await;
    let command =
        |op: &str| json!({"action":"vram_stress","value":{"id":"manager-load-test","op":op}});
    for op in ["start", "poll", "stop"] {
        let answer = guest.ask("settings.form", command(op)).await;
        assert_eq!(answer["data"]["code"], "forbidden");
    }
    let mut invalid = command("start");
    invalid["value"]["base_url"] = json!("https://other.invalid/v1");
    assert_eq!(
        admin.ask("settings.form", invalid).await["data"]["code"],
        "settings_failed"
    );
    assert!(!host.stress().active());
    for op in ["start", "poll", "stop"] {
        let reply = admin.ask("settings.form", command(op)).await;
        assert_eq!(reply["type"], "settings.form", "{reply}");
        assert_eq!(reply["data"]["value"]["active"], op != "stop");
        assert!(
            reply["data"]["value"]["models"]
                .as_array()
                .unwrap()
                .is_empty()
        );
        assert_eq!(host.stress().active(), op != "stop");
        if op == "start" {
            assert!(!host.can_update(std::time::Duration::ZERO));
            assert_eq!(
                guest.ask("settings.form", command("stop")).await["data"]["code"],
                "forbidden"
            );
        }
    }
    host.stop().await;
}

#[tokio::test]
async fn only_the_designated_device_can_configure_a_standalone_server() {
    let folder = TempDir::new().unwrap();
    let path = folder.path();
    choose_storage(path);
    let store = loki_server::open_configured_store(path).await.unwrap();
    let (device, token) = store.add_device("manager").await.unwrap();
    let (_, other) = store.add_device("other").await.unwrap();
    drop(store);
    loki_server::set_setting(path, "server.settings_device", &device.id).unwrap();
    let mut control = loki_server::Control::take(path).unwrap();
    let host = start_with_owner(path, "127.0.0.1:0", None).await.unwrap();
    let (mut guest, welcome) = Client::connect(&host, &other).await;
    assert_eq!(welcome["data"]["can_configure"], false);
    let section = json!({"section": "reply"});
    for (kind, data) in [
        ("settings.get", section.clone()),
        ("settings.restart", Value::Null),
    ] {
        let answer = guest.ask(kind, data).await;
        assert_eq!(answer["data"]["code"], "forbidden");
    }
    let (mut admin, welcome) = Client::connect(&host, &token).await;
    assert_eq!(welcome["data"]["can_configure"], true);
    assert_eq!(welcome["data"]["owner"], false);
    let compress = json!({"action":"context_compression","value":{
        "previous":{"enabled":true,"threshold":80},"next":{"enabled":true,"threshold":70}
    }});
    assert_eq!(
        guest.ask("settings.form", compress.clone()).await["data"]["code"],
        "forbidden"
    );
    assert_eq!(
        admin.ask("settings.form", compress.clone()).await["data"]["value"]["threshold"],
        70
    );
    assert_eq!(
        admin.ask("settings.form", compress).await["data"]["code"],
        "settings_failed"
    );
    let denied = admin.ask("settings.get", json!({"section":"server"})).await;
    assert_eq!(denied["data"]["code"], "unknown_section");
    let before = admin.ask("settings.get", section.clone()).await;
    let mut change =
        json!({"section":"reply", "previous":before["data"]["text"], "text":"components = false"});
    let denied = guest.ask("settings.set", change.clone()).await;
    assert_eq!(denied["data"]["code"], "forbidden");
    let saved = admin.ask("settings.set", change.clone()).await;
    assert_eq!(saved["type"], "settings.value", "{saved}");
    assert!(!HostConfig::look(path).unwrap().reply.components);
    let conflict = admin.ask("settings.set", change.clone()).await;
    assert_eq!(conflict["data"]["code"], "conflict");
    change["previous"] = saved["data"]["text"].clone();
    change["text"] = json!("components = 42");
    let invalid = admin.ask("settings.set", change).await;
    assert_eq!(invalid["data"]["code"], "invalid_settings");
    assert!(!HostConfig::look(path).unwrap().reply.components);
    let read = json!({"action":"read","value":null});
    let denied = guest.ask("settings.form", read.clone()).await;
    assert_eq!(denied["data"]["code"], "forbidden");
    let enable = json!({"action":"remark_memory","value":{"previous":false,"enabled":true}});
    let denied = guest.ask("settings.form", enable.clone()).await;
    assert_eq!(denied["data"]["code"], "forbidden");
    let updated = admin.ask("settings.form", enable.clone()).await;
    assert_eq!(updated["data"]["value"]["enabled"], true, "{updated}");
    assert!(!HostConfig::look(path).unwrap().reply.components);
    let stale = admin.ask("settings.form", enable).await;
    assert_eq!(stale["data"]["code"], "settings_failed");
    let forms = admin.ask("settings.form", read).await;
    assert_eq!(forms["type"], "settings.form", "{forms}");
    let settings = &forms["data"]["value"];
    for key in [
        "model", "memory", "hearing", "files", "search", "commands", "dream",
    ] {
        assert!(settings[key].is_object(), "{key}");
    }
    assert!(settings.get("voice").is_none());
    assert!(settings["helpers"].get("voice").is_none());
    let speech = admin.ask("speech.get", json!({"text":"test"})).await;
    assert_eq!(speech["data"]["code"], "no_voice");
    assert!(settings.get("server").is_none());
    let directory = tempfile::tempdir().unwrap();
    let mut edit = json!({"action":"save","value":{"section":"files","previous":settings["files"],
        "change":{"folders":[path],"write":true}}});
    let denied = admin.ask("settings.form", edit.clone()).await;
    assert_eq!(denied["data"]["code"], "settings_failed");
    edit["value"]["change"]["folders"] = json!([directory.path()]);
    let denied = guest.ask("settings.form", edit.clone()).await;
    assert_eq!(denied["data"]["code"], "forbidden");
    let answer = admin.ask("settings.form", edit.clone()).await;
    assert_eq!(answer["type"], "settings.form", "{answer}");
    let config = HostConfig::look(path).unwrap();
    assert!(config.tools.write);
    assert_eq!(config.tools.folders, [directory.path()]);
    let conflict = admin.ask("settings.form", edit).await;
    assert_eq!(conflict["data"]["code"], "settings_failed");
    let set = json!({"action":"save","value":{"section":"model","previous":settings["model"],
        "change":{"kind":"openai_compatible","model":"test","base_url":"http://127.0.0.1:11434/v1","api_key":"test-private-value"}}});
    let answer = admin.ask("settings.form", set).await;
    assert_eq!(answer["type"], "settings.form", "{answer}");
    assert!(!answer.to_string().contains("test-private-value"));
    let model = &answer["data"]["value"]["model"];
    assert_eq!(model["limits"]["max_output_tokens"], 2048);
    let limits = json!({"context_tokens":32768,"max_output_tokens":4096});
    let edit = json!({"action":"save","value":{"section":"model","previous":model,
        "change":{"kind":"openai_compatible","model":"test","base_url":"http://127.0.0.1:11434/v1",
        "api_key":null,"limits":limits}}});
    let denied = guest.ask("settings.form", edit.clone()).await;
    assert_eq!(denied["data"]["code"], "forbidden");
    let mut invalid = edit.clone();
    invalid["value"]["change"]["limits"]["max_output_tokens"] = json!(32768);
    assert_eq!(
        admin.ask("settings.form", invalid).await["data"]["code"],
        "settings_failed"
    );
    let saved = admin.ask("settings.form", edit.clone()).await;
    assert_eq!(saved["data"]["value"]["model"]["limits"], limits);
    assert_eq!(
        HostConfig::look(path).unwrap().model["max_output_tokens"].as_integer(),
        Some(4096)
    );
    assert_eq!(
        admin.ask("settings.form", edit).await["data"]["code"],
        "settings_failed"
    );
    // A picture goes only to the service its sender was told about.
    let look = json!({"action":"look","value":{"picture":"","said":[],"model":"",
        "service":"https://elsewhere.example/v1"}});
    let denied = guest.ask("settings.form", look.clone()).await;
    assert_eq!(denied["data"]["code"], "forbidden");
    let denied = admin.ask("settings.form", look).await;
    assert_eq!(denied["data"]["code"], "settings_failed");
    let list = admin.ask("device.list", Value::Null).await;
    assert_eq!(list["type"], "device.list");
    let refuse = admin.ask("device.revoke", json!({"id":device.id})).await;
    assert_eq!(refuse["data"]["code"], "forbidden");
    let restart = admin.ask("settings.restart", Value::Null).await;
    assert_eq!(restart["type"], "ok");
    assert_eq!(control.next().await, loki_server::Action::Restart);
    host.stop().await;
}

mod prompt_sync {
    use super::*;
    use std::fs;

    const SERVER: [&str; 2] = ["fixture-server-personality", "fixture-server-system"];
    const CLIENT: [&str; 2] = ["fixture-client-personality", "fixture-client-system"];
    const FILES: [&str; 2] = ["personality.md", "system_prompt.md"];

    async fn configured(path: &Path, owner: Option<String>) -> (Host, Client) {
        // macOS can put temporary folders under the /var symlink. Resolve the
        // trusted fixture root before the host checks for linked prompt paths.
        let root = path.canonicalize().unwrap();
        let path = root.as_path();
        for (file, text) in FILES.into_iter().zip(SERVER) {
            fs::write(path.join(file), text).unwrap();
        }
        choose_storage(path);
        let store = loki_server::open_configured_store(path).await.unwrap();
        let (device, token) = store.add_device("manager").await.unwrap();
        drop(store);
        loki_server::set_setting(path, "server.settings_device", &device.id).unwrap();
        let host = start_with_owner(path, "127.0.0.1:0", owner).await.unwrap();
        let (admin, welcome) = Client::connect(&host, &token).await;
        assert_eq!(welcome["data"]["can_configure"], true);
        (host, admin)
    }

    fn assert_files(path: &Path, docs: [&str; 2]) {
        for (file, text) in FILES.into_iter().zip(docs) {
            assert_eq!(fs::read_to_string(path.join(file)).unwrap(), text, "{file}");
        }
    }

    fn update(expected: &str, [personality, system_prompt]: [&str; 2]) -> Value {
        json!({
            "expected": expected,
            "docs": {"personality": personality, "system_prompt": system_prompt}
        })
    }

    async fn form(client: &mut Client, action: &str, value: Value) -> Value {
        let request = json!({"action":action,"value":value});
        let reply = client.ask("settings.form", request).await;
        assert!(
            !reply.to_string().contains("fixture-"),
            "{action} leaked prompt text"
        );
        reply
    }

    async fn revision(admin: &mut Client) -> String {
        let status = form(admin, "prompt_status", Value::Null).await;
        assert_eq!(status["type"], "settings.form", "{status}");
        let rev = status["data"]["value"]["revision"].as_str().unwrap();
        assert_eq!(rev.len(), 64);
        assert!(
            rev.bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        );
        assert_eq!(status["data"], json!({"value":{"revision":rev}}));
        rev.to_owned()
    }

    #[tokio::test]
    async fn rejects_non_admins_and_extra_prompt_fields() {
        let folder = TempDir::new().unwrap();
        let path = folder.path();
        let (host, mut admin) = configured(path, Some(OWNER.into())).await;
        let (mut owner, welcome) = Client::connect(&host, OWNER).await;
        assert_eq!(welcome["data"]["owner"], true);
        assert_eq!(welcome["data"]["can_configure"], false);
        let added = owner.ask("device.add", json!({"name":"guest"})).await;
        let token = added["data"]["token"].as_str().unwrap();
        let (mut guest, welcome) = Client::connect(&host, token).await;
        assert_eq!(welcome["data"]["can_configure"], false);

        let before = revision(&mut admin).await;
        let change = update(&before, CLIENT);
        for peer in [&mut guest, &mut owner] {
            let requests = [
                ("prompt_status", Value::Null),
                ("prompt_sync", change.clone()),
            ];
            for (action, value) in requests {
                let denied = form(peer, action, value).await;
                assert_eq!(denied["type"], "error");
                assert_eq!(denied["data"]["code"], "forbidden", "{denied}");
            }
        }

        let denied = form(&mut admin, "prompt_status", json!({"path":"extra.md"})).await;
        assert_eq!(denied["data"]["code"], "settings_failed", "{denied}");
        let mut extra_field = change.clone();
        extra_field["path"] = json!("extra.md");
        let mut extra_file = change;
        extra_file["docs"]["extra.md"] = json!("fixture-extra");
        for invalid in [extra_field, extra_file] {
            let denied = form(&mut admin, "prompt_sync", invalid).await;
            assert_eq!(denied["data"]["code"], "settings_failed", "{denied}");
        }
        assert_eq!(revision(&mut admin).await, before);
        assert_files(path, SERVER);
        assert!(!path.join("extra.md").exists());
        let backups = path.join("prompt-backups");
        assert!(!backups.exists() || fs::read_dir(backups).unwrap().next().is_none());
        host.stop().await;
    }

    #[tokio::test]
    async fn sync_backs_up_the_originals_once_and_updates_the_next_turn() {
        use std::time::{Duration, UNIX_EPOCH};

        let folder = TempDir::new().unwrap();
        let path = folder.path();
        let (url, requests) = sharp_eyed_model().await;
        let table = format!("kind = \"openai_compatible\"\nbase_url = \"{url}\"\nmodel = \"m\"");
        HostConfig::replace_table(path, "model", &table.parse().unwrap()).unwrap();
        let (host, mut admin) = configured(path, None).await;
        let conversation = admin.new_conversation().await;
        let system = || {
            let requests = requests.lock().unwrap();
            let last = requests.iter().rfind(|r| r["stream"] == true).unwrap();
            let message = &last["messages"][0];
            assert_eq!(message["role"], "system");
            message["content"].as_str().unwrap().to_owned()
        };
        let before = revision(&mut admin).await;
        admin.say(&conversation, "before", "first turn").await;
        assert_eq!(admin.finished("before").await["status"], "completed");
        let original = system();
        assert!(SERVER.iter().all(|text| original.contains(*text)));

        let saved = form(&mut admin, "prompt_sync", update(&before, CLIENT)).await;
        assert_eq!(saved["type"], "settings.form", "{saved}");
        assert_files(path, CLIENT);
        let backups = path.join("prompt-backups");
        let mut entries = fs::read_dir(&backups).unwrap();
        let backup = entries.next().expect("one new prompt backup").unwrap();
        assert!(entries.next().is_none());
        let id = backup.file_name().into_string().unwrap();
        assert!(backup.file_type().unwrap().is_dir());
        assert_files(&backup.path(), SERVER);
        assert_eq!(fs::read_dir(backup.path()).unwrap().count(), 2);

        // Read the next turn before another status request can refresh the prompt.
        admin.say(&conversation, "after", "second turn").await;
        assert_eq!(admin.finished("after").await["status"], "completed");
        let current = system();
        assert!(CLIENT.iter().all(|text| current.contains(*text)));
        assert!(SERVER.iter().all(|text| !current.contains(*text)));
        let after = revision(&mut admin).await;
        assert_ne!(after, before);
        assert_eq!(
            saved["data"],
            json!({"value":{"revision":after,"backup":id}})
        );

        // A fixed timestamp detects even a same-byte rewrite without relying on sleeps.
        let marker = UNIX_EPOCH + Duration::from_secs(1_600_000_000);
        for file in FILES {
            fs::File::options()
                .write(true)
                .open(path.join(file))
                .unwrap()
                .set_modified(marker)
                .unwrap();
        }
        let stale = form(&mut admin, "prompt_sync", update(&before, SERVER)).await;
        assert_eq!(stale["data"]["code"], "settings_failed", "{stale}");
        assert_files(path, CLIENT);
        let same = form(&mut admin, "prompt_sync", update(&after, CLIENT)).await;
        assert_eq!(same["type"], "settings.form", "{same}");
        assert_eq!(
            same["data"],
            json!({"value":{"revision":after,"backup":null}})
        );
        assert_files(path, CLIENT);
        for file in FILES {
            let modified = fs::metadata(path.join(file)).unwrap().modified().unwrap();
            assert_eq!(modified, marker, "{file} was rewritten");
        }
        assert_eq!(fs::read_dir(backups).unwrap().count(), 1);
        assert_files(&backup.path(), SERVER);
        host.stop().await;
    }
}

#[tokio::test]
async fn two_devices_share_one_conversation() {
    let folder = TempDir::new().unwrap();
    let host = start(folder.path()).await.unwrap();
    let (mut owner, welcome) = Client::connect(&host, OWNER).await;
    assert_eq!(welcome["data"]["owner"], true);
    let added = owner.ask("device.add", json!({"name": "筆電"})).await;
    let token = added["data"]["token"].as_str().unwrap();

    let (mut laptop, welcome) = Client::connect(&host, token).await;
    assert_eq!(welcome["data"]["owner"], false);
    assert_eq!(welcome["data"]["device_name"], "筆電");

    let conversation = owner.new_conversation().await;
    owner.say(&conversation, "t1", "帶傘").await;
    owner.finished("t1").await;

    let opened = laptop
        .ask("conversation.open", json!({"id": conversation}))
        .await;
    assert_eq!(opened["data"]["turns"][0]["user_text"], "帶傘");
    laptop.say(&conversation, "t2", "剛才說什麼").await;
    // Both see the answer, and it uses what the other device said.
    for client in [&mut owner, &mut laptop] {
        let turn = client.finished("t2").await;
        assert!(turn["reply_text"].as_str().unwrap().contains("帶傘"));
        assert_eq!(turn["device"], "筆電");
    }

    let trace = laptop.ask("turn.trace", json!({"turn_id": "t2"})).await;
    let kinds: Vec<_> = trace["data"]["steps"]
        .as_array()
        .unwrap()
        .iter()
        .map(|step| step["detail"]["kind"].as_str().unwrap())
        .collect();
    assert_eq!(
        kinds,
        [
            "received",
            "context_built",
            "model_called",
            "first_token",
            "completed"
        ]
    );

    let devices = owner.ask("device.list", Value::Null).await;
    assert_eq!(devices["data"]["items"][0]["online"], true);
    let refused = laptop.ask("device.list", Value::Null).await;
    assert_eq!(refused["data"]["code"], "forbidden");
    host.stop().await;
}

#[tokio::test]
async fn strangers_are_turned_away() {
    let folder = TempDir::new().unwrap();
    let host = start(folder.path()).await.unwrap();
    let (mut stranger, answer) = Client::connect(&host, "guess").await;
    assert_eq!(answer["data"]["code"], "unauthorized");
    assert!(stranger.next().await.is_none());

    let mut early = Client::raw(&host).await;
    let answer = early.ask("conversation.list", Value::Null).await;
    assert_eq!(answer["data"]["code"], "hello_expected");

    let mut old = Client::raw(&host).await;
    old.send(&json!({"v": 99, "type": "hello", "data": {"token": OWNER, "device_name": ""}}))
        .await;
    assert_eq!(
        old.next().await.unwrap()["data"]["code"],
        "version_mismatch"
    );

    for (origin, allowed) in [("https://evil.example", false), ("tauri://localhost", true)] {
        let mut request = format!("ws://{}/v1/ws", host.address())
            .into_client_request()
            .unwrap();
        request
            .headers_mut()
            .insert("origin", origin.parse().unwrap());
        assert_eq!(connect_async(request).await.is_ok(), allowed, "{origin}");
    }
    host.stop().await;
}

#[tokio::test]
async fn conversations_survive_a_restart() {
    let folder = TempDir::new().unwrap();
    let host = start(folder.path()).await.unwrap();
    let (mut client, _) = Client::connect(&host, OWNER).await;
    let conversation = client.new_conversation().await;
    client.say(&conversation, "t1", "鑰匙在抽屜").await;
    client.finished("t1").await;
    // Stopping mid-reply saves what was said so far.
    client.say(&conversation, "t2", "慢慢說").await;
    while client.next().await.unwrap()["type"] != "turn.delta" {}
    host.stop().await;

    let host = start(folder.path()).await.unwrap();
    let (mut client, _) = Client::connect(&host, OWNER).await;
    let opened = client
        .ask("conversation.open", json!({"id": conversation}))
        .await;
    let turns = opened["data"]["turns"].as_array().unwrap();
    assert_eq!(turns[0]["status"], "completed");
    assert_eq!(turns[1]["status"], "cancelled");
    assert!(!turns[1]["reply_text"].as_str().unwrap().is_empty());
    host.stop().await;
}

#[tokio::test]
async fn only_one_host_per_data_folder() {
    let folder = TempDir::new().unwrap();
    let host = start(folder.path()).await.unwrap();
    assert!(matches!(
        start(folder.path()).await.err(),
        Some(HostError::InUse(_))
    ));
    host.stop().await;
    start(folder.path()).await.unwrap().stop().await;
}

#[tokio::test]
async fn status_and_errors_are_specific() {
    let folder = TempDir::new().unwrap();
    let host = start(folder.path()).await.unwrap();
    let (mut client, _) = Client::connect(&host, OWNER).await;
    let status = client.ask("status.get", Value::Null).await;
    assert_eq!(status["data"]["status"]["model_state"], "ready");
    let missing = client.ask("conversation.open", json!({"id": "nope"})).await;
    assert_eq!(missing["data"]["code"], "not_found");
    client.send(&json!({"v": 1, "type": "make.coffee"})).await;
    assert_eq!(client.next().await.unwrap()["data"]["code"], "bad_message");
    let conversation = client.new_conversation().await;
    let empty = client.say(&conversation, "t", "  ").await;
    assert_eq!(empty["data"]["code"], "empty_message");
    host.stop().await;
}

/// Acceptance: no key or token in the database, trace or config.
#[tokio::test]
async fn a_minute_of_talking_fits_and_a_host_that_cannot_hear_says_so() {
    let folder = tempfile::tempdir().unwrap();
    let host = start(folder.path()).await.unwrap();
    let (mut client, _) = Client::connect(&host, OWNER).await;
    let status = client.ask("status.get", Value::Null).await;
    assert_eq!(status["data"]["status"]["can_hear"], false);
    let minute = "A".repeat(60 * 32_000 / 3 * 4);
    let recording = json!({"audio": minute, "media_type": "audio/wav"});
    let answer = client.ask("transcript.get", recording).await;
    assert_eq!(answer["data"]["code"], "no_hearing");
}

#[tokio::test]
async fn translation_is_a_direct_request_and_does_not_create_a_chat_or_audio() {
    let folder = tempfile::tempdir().unwrap();
    let host = start(folder.path()).await.unwrap();
    let (mut client, _) = Client::connect(&host, OWNER).await;
    let before = client.ask("conversation.list", Value::Null).await;
    let answer = client
        .ask("speech.translate", json!({"text":"字".repeat(601)}))
        .await;
    assert_eq!(answer["data"]["code"], "translation_failed");
    assert!(answer["data"].get("audio").is_none());
    let after = client.ask("conversation.list", Value::Null).await;
    assert_eq!(before["data"], after["data"]);
    assert!(
        client
            .skipped
            .iter()
            .all(|msg| msg["type"] != "turn.status")
    );
    host.stop().await;
}

#[tokio::test]
async fn paired_chat_summarizes_with_its_own_model_and_keeps_the_original_turns() {
    use axum::{Json, Router, http::header, routing::post};
    use std::sync::{Arc, Mutex};
    let sent = Arc::new(Mutex::new(Vec::new()));
    let calls = sent.clone();
    let reply = move |Json(body): Json<Value>| async move {
        let summary = body["messages"][0]["content"]
            .as_str()
            .unwrap()
            .contains("摘要整理員");
        let line = if summary {
            "使用者已決定藍色。"
        } else {
            "收到。"
        };
        calls.lock().unwrap().push(body);
        let delta = json!({"choices":[{"delta":{"content":line}}]});
        let end = json!({"choices":[{"delta":{},"finish_reason":"stop"}],"usage":{"prompt_tokens":123,"completion_tokens":7}});
        (
            [(header::CONTENT_TYPE, "text/event-stream")],
            format!("data: {delta}\n\ndata: {end}\n\ndata: [DONE]\n\n"),
        )
    };
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let app = Router::new().route("/v1/chat/completions", post(reply));
    let server = tokio::spawn(async move { axum::serve(listener, app).await });
    let folder = TempDir::new().unwrap();
    let dir = folder.path();
    HostConfig::load(dir).unwrap();
    std::fs::write(dir.join("personality.md"), "You are a test assistant.").unwrap();
    let model = format!(
        "kind='openai_compatible'\nbase_url='http://{addr}/v1'\nmodel='fixture'\ncontext_tokens=4096\nmax_output_tokens=512"
    );
    for (section, table) in [
        ("model", &*model),
        ("memory", "kind='off'"),
        ("tools", "enabled=false"),
        ("reply", "components=false"),
    ] {
        HostConfig::replace_table(dir, section, &table.parse().unwrap()).unwrap();
    }
    let host = start(dir).await.unwrap();
    let (mut owner, _) = Client::connect(&host, OWNER).await;
    let added = owner
        .ask("device.add", json!({"name":"test desktop"}))
        .await;
    let (mut client, _) = Client::connect(&host, added["data"]["token"].as_str().unwrap()).await;
    let chat = client.new_conversation().await;
    let first = format!("決定使用藍色。{}", "原文".repeat(190));
    let mut seen_summary = false;
    for n in 0..7 {
        let id = format!("compact-{n}");
        let text = if n == 0 {
            first.clone()
        } else if seen_summary {
            "請繼續。".into()
        } else {
            format!("選項 {n} {}", "資料".repeat(190))
        };
        assert_eq!(client.say(&chat, &id, &text).await["type"], "turn.status");
        let finished =
            tokio::time::timeout(std::time::Duration::from_secs(10), client.finished(&id))
                .await
                .unwrap();
        assert_eq!(finished["reply_text"], "收到。");
        let trace = client.ask("turn.trace", json!({"turn_id":id})).await;
        let steps = trace["data"]["steps"].as_array().unwrap();
        let detail = steps
            .iter()
            .map(|s| &s["detail"])
            .find(|d| d["kind"] == "context_built")
            .unwrap();
        if let Some(info) = detail.get("compression") {
            assert!(info["fallback"].is_null());
            assert!(detail["included"].as_u64().unwrap() >= 6);
            assert!(
                detail["estimated_tokens"].as_u64().unwrap()
                    <= detail["budget_tokens"].as_u64().unwrap()
            );
            assert_eq!(info["reused"], seen_summary, "round {n}: {detail}");
            let requests = sent.lock().unwrap();
            let last = &requests.last().unwrap()["messages"];
            assert!(
                last[1]["content"]
                    .as_str()
                    .unwrap()
                    .contains("使用者已決定藍色。")
            );
            assert_eq!(last.as_array().unwrap().last().unwrap()["content"], text);
            if seen_summary {
                assert_eq!(requests.len(), n + 2);
                assert_eq!(finished["usage"]["output_tokens"], 7);
                break;
            }
            let summary = &requests[requests.len() - 2];
            assert_eq!(summary["model"], "fixture");
            assert!(summary["tools"].is_null());
            assert_eq!(finished["usage"]["output_tokens"], 14);
            seen_summary = true;
        }
        assert!(n < 6, "missing summary or cache reuse");
    }
    let stored = client.ask("conversation.open", json!({"id":chat})).await;
    assert_eq!(stored["data"]["turns"][0]["user_text"], first);
    assert!(
        stored["data"]["turns"]
            .as_array()
            .unwrap()
            .iter()
            .all(|t| t["reply_text"] == "收到。")
    );
    host.stop().await;
    server.abort();
}

#[tokio::test]
async fn secrets_never_reach_the_disk_in_the_clear() {
    const KEY: &str = "sk-very-secret-key";
    let folder = TempDir::new().unwrap();
    let model = "kind = \"openai_compatible\"\nbase_url = \"http://127.0.0.1:1/v1\"\nmodel = \"m\"\napi_key_env = \"LOKI_TEST_ONLY_KEY\""
        .parse()
        .unwrap();
    HostConfig::replace_table(folder.path(), "model", &model).unwrap();
    let error = start(folder.path()).await.err().unwrap().to_string();
    assert!(error.contains("LOKI_TEST_ONLY_KEY is not set"), "{error}");

    let secrets = folder.path().join(loki_server::SECRETS_FILE);
    std::fs::write(&secrets, format!("LOKI_TEST_ONLY_KEY={KEY}\n")).unwrap();
    let host = start(folder.path()).await.unwrap();
    let (mut client, _) = Client::connect(&host, OWNER).await;
    let added = client.ask("device.add", json!({"name": "x"})).await;
    let token = added["data"]["token"].as_str().unwrap().to_owned();
    let conversation = client.new_conversation().await;
    client.say(&conversation, "t1", "hi").await;
    let turn = client.finished("t1").await;
    assert_eq!(turn["error"]["kind"], "unreachable");

    let mut checked = 0;
    for entry in std::fs::read_dir(folder.path()).unwrap() {
        let path = entry.unwrap().path();
        // Windows does not let anyone read the locked file; it is empty anyway.
        if path == secrets || path.ends_with("loki.lock") {
            continue;
        }
        let bytes = std::fs::read(&path).unwrap();
        for secret in [KEY, &token, OWNER] {
            let found = bytes.windows(secret.len()).any(|w| w == secret.as_bytes());
            assert!(!found, "{} contains a secret", path.display());
        }
        checked += 1;
    }
    assert!(checked >= 2);
    host.stop().await;
}

#[tokio::test]
async fn an_avatar_follows_every_conversation_and_can_be_asked_to_move() {
    let folder = TempDir::new().unwrap();
    let host = start(folder.path()).await.unwrap();
    let (mut avatar, _) = Client::connect(&host, OWNER).await;
    let watch = json!({"actions": ["happy"]});
    assert_eq!(avatar.ask("activity.watch", watch).await["type"], "ok");

    let (mut owner, _) = Client::connect(&host, OWNER).await;
    let conversation = owner.new_conversation().await;
    owner.say(&conversation, "t1", "開心一點").await;
    let mut played = false;
    let mut ended = false;
    loop {
        let message = avatar.next().await.expect("the avatar to be told");
        assert_ne!(
            message["type"], "turn.step",
            "the avatar never needs tool output"
        );
        if message["type"] == "avatar.play" {
            assert_eq!(message["data"]["action"], "happy");
            played = true;
        }
        if message["type"] == "avatar.tool_finished" {
            assert_eq!(message["data"], json!({"turn_id":"t1"}));
            ended = true;
        }
        let turn = &message["data"]["turn"];
        if message["type"] == "turn.status" && turn["id"] == "t1" && !turn["finished_at"].is_null()
        {
            assert!(turn["reply_text"].as_str().unwrap().contains("跳"));
            break;
        }
    }
    assert!(played && ended);
    host.stop().await;
}

#[tokio::test]
async fn a_page_is_only_read_after_a_yes_and_facts_can_be_managed() {
    let folder = TempDir::new().unwrap();
    let host = start(folder.path()).await.unwrap();
    let (mut owner, _) = Client::connect(&host, OWNER).await;
    let conversation = owner.new_conversation().await;
    owner.say(&conversation, "t1", "讀這個網頁").await;
    let pending = loop {
        let message = owner.next().await.expect("a question");
        let pending = &message["data"]["turn"]["pending"];
        if !pending.is_null() {
            break pending.clone();
        }
    };
    assert_eq!(pending["name"], "read_web_page");
    let no = json!({"turn_id": "t1", "call_id": pending["call_id"], "allow": false});
    owner.ask("turn.approve", no).await;
    let done = owner.finished("t1").await;
    assert!(
        done["reply_text"]
            .as_str()
            .unwrap()
            .contains("did not allow")
    );

    owner.say(&conversation, "t2", "記住我住台南").await;
    owner.finished("t2").await;
    let list = owner.ask("memory.list", Value::Null).await;
    let fact = &list["data"]["items"][0];
    assert_eq!(fact["text"], "記住我住台南");
    owner.ask("memory.remove", json!({"id": fact["id"]})).await;
    let list = owner.ask("memory.list", Value::Null).await;
    assert_eq!(list["data"]["items"], json!([]));
    host.stop().await;
}

#[tokio::test]
async fn a_yes_for_a_while_is_the_owners_to_give() {
    let folder = TempDir::new().unwrap();
    let host = start(folder.path()).await.unwrap();
    let (mut owner, _) = Client::connect(&host, OWNER).await;
    let added = owner.ask("device.add", json!({"name": "手機"})).await;
    let token = added["data"]["token"].as_str().unwrap().to_owned();
    let (mut phone, _) = Client::connect(&host, &token).await;

    let yes = json!({"turn_id": "t", "call_id": "c", "allow": true, "lasting": true});
    let refused = phone.ask("turn.approve", yes.clone()).await;
    assert_eq!(refused["data"]["code"], "forbidden");
    assert_eq!(owner.ask("turn.approve", yes).await["type"], "ok");
    // A single yes, and taking a yes back, are fine from anywhere.
    let once = json!({"turn_id": "t", "call_id": "c", "allow": true});
    assert_eq!(phone.ask("turn.approve", once).await["type"], "ok");
    let end = json!({"conversation_id": "x"});
    assert_eq!(phone.ask("trust.end", end).await["type"], "ok");
    host.stop().await;
}

#[tokio::test]
async fn another_device_hands_over_a_file_that_goes_with_the_conversation() {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    let folder = TempDir::new().unwrap();
    let host = start(folder.path()).await.unwrap();
    let (mut owner, _) = Client::connect(&host, OWNER).await;
    let conversation = owner.new_conversation().await;
    let added = owner.ask("device.add", json!({"name": "手機"})).await;
    let token = added["data"]["token"].as_str().unwrap().to_owned();
    let (mut phone, _) = Client::connect(&host, &token).await;

    let part = STANDARD.encode(vec![b'a'; 1024 * 1024]);
    let mut file = json!({"conversation_id": conversation, "name": "筆記.txt", "data": &part});
    let answer = phone.ask("file.add", file.clone()).await;
    assert_eq!(answer["type"], "file.added");
    file["path"] = answer["data"]["path"].clone();
    file["data"] = json!(STANDARD.encode("b"));
    let again = phone.ask("file.add", file.clone()).await;
    assert_eq!(again["data"]["path"], file["path"]);
    let path = Path::new(again["data"]["path"].as_str().unwrap());
    assert_eq!(path.metadata().unwrap().len(), 1024 * 1024 + 1);

    // More at once than are taken at once: none is lost.
    for number in 0..20 {
        let data = json!({"conversation_id": conversation, "name": "a.bin", "data": part});
        phone
            .send(&json!({"v": 1, "request_id": format!("p{number}"), "type": "file.add", "data": data}))
            .await;
    }
    for _ in 0..20 {
        assert_eq!(phone.next().await.unwrap()["type"], "file.added");
    }

    file["path"] = json!(folder.path().join("config.toml"));
    let refused = phone.ask("file.add", file.clone()).await;
    assert_eq!(refused["data"]["code"], "bad_message");

    let gone = json!({"id": conversation});
    assert_eq!(owner.ask("conversation.delete", gone).await["type"], "ok");
    assert!(!path.exists());
    file["path"] = Value::Null;
    let late = phone.ask("file.add", file).await;
    assert_eq!(late["data"]["code"], "not_found");
    host.stop().await;
}

/// A model service that says the same to everyone.
async fn service(answer: Value) -> String {
    use axum::{Router, http::header, routing::post};
    let delta = json!({"choices": [{"delta": {"content": answer.to_string()}}]});
    let end = json!({"choices": [{"delta": {}, "finish_reason": "stop"}]});
    let body = format!("data: {delta}\n\ndata: {end}\n\ndata: [DONE]\n\n");
    let reply = move || async move { ([(header::CONTENT_TYPE, "text/event-stream")], body) };
    let router = Router::new().route("/v1/chat/completions", post(reply));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, router).await });
    format!("http://{address}/v1")
}

#[tokio::test]
async fn a_dream_is_told_to_everybody_and_can_be_undone() {
    let folder = TempDir::new().unwrap();
    let idea = json!({"do": "add", "fact": "養了一隻貓", "quote": "我家的貓"});
    let model = format!(
        "kind = \"openai_compatible\"\nbase_url = \"{}\"\nmodel = \"m\"",
        service(idea).await
    );
    HostConfig::load(folder.path()).unwrap();
    for (name, table) in [("model", &*model), ("dream", "enabled = true")] {
        let table = table.parse().unwrap();
        HostConfig::replace_table(folder.path(), name, &table).unwrap();
    }
    let host = start(folder.path()).await.unwrap();
    let (mut owner, _) = Client::connect(&host, OWNER).await;
    let added = owner.ask("device.add", json!({"name": "手機"})).await;
    let token = added["data"]["token"].as_str().unwrap().to_owned();
    let (mut phone, _) = Client::connect(&host, &token).await;
    let refused = phone.ask("dream.start", Value::Null).await;
    assert_eq!(refused["data"]["code"], "forbidden");

    let conversation = owner.new_conversation().await;
    owner.say(&conversation, "t1", "我家的貓叫豆豆").await;
    owner.finished("t1").await;
    // Refused for a moment, until the conversation has come to rest.
    let report = loop {
        assert_eq!(owner.ask("dream.start", Value::Null).await["type"], "ok");
        let dreamt = loop {
            let message = phone.next().await.expect("news of the dream");
            if message["type"] == "dreamt" {
                break message;
            }
        };
        if !dreamt["data"]["report"].is_null() {
            break dreamt["data"]["report"].clone();
        }
    };
    assert_eq!(report, json!({"added": 1, "merged": 0, "conflicts": 0}));

    let list = owner.ask("memory.list", Value::Null).await["data"].take();
    assert_eq!(list["can_dream"], true);
    assert_eq!(list["items"][0]["text"], "養了一隻貓");
    assert_eq!(list["changes"][0]["because"], "我家的貓");
    let undo = json!({"change_id": list["changes"][0]["id"]});
    assert_eq!(owner.ask("dream.undo", undo.clone()).await["type"], "ok");
    assert_eq!(
        owner.ask("dream.undo", undo).await["data"]["code"],
        "not_found"
    );
    let list = owner.ask("memory.list", Value::Null).await["data"].take();
    assert_eq!((&list["items"], &list["changes"]), (&json!([]), &json!([])));
    host.stop().await;
}

#[tokio::test]
async fn pictures_come_only_from_where_loki_may_look() {
    let folder = TempDir::new().unwrap();
    let photos = TempDir::new().unwrap();
    for place in [folder.path(), photos.path()] {
        image::RgbImage::new(1_440, 720)
            .save(place.join("a.png"))
            .unwrap();
    }
    HostConfig::load(folder.path()).unwrap();
    let path = HostConfig::path(folder.path());
    let text = std::fs::read_to_string(&path).unwrap();
    // Single quotes, because a path on Windows has backslashes.
    let opened = format!("folders = ['{}']", photos.path().display());
    // The first is the one of [tools].
    std::fs::write(&path, text.replacen("folders = []", &opened, 1)).unwrap();

    let host = start(folder.path()).await.unwrap();
    let (mut client, _) = Client::connect(&host, OWNER).await;
    let conversation = client.new_conversation().await;
    client.say(&conversation, "t1", "照片").await;
    client.finished("t1").await;

    let inside = photos.path().join("a.png").display().to_string();
    let shown = client
        .ask("picture.get", json!({"turn_id": "t1", "src": inside}))
        .await;
    assert_eq!(shown["type"], "picture");
    assert_eq!(shown["data"]["media_type"], "image/jpeg");
    assert_eq!(shown["data"]["width"], 720);
    assert_eq!(shown["data"]["height"], 360);
    assert!(shown["data"]["data"].as_str().unwrap().starts_with("/9j/"));

    let outside = folder.path().join("a.png").display().to_string();
    for src in [&outside, "web:1a2b3c4d", "https://example.com/a.png"] {
        let ask = json!({"turn_id": "t1", "src": src, "large": true});
        let refused = client.ask("picture.get", ask).await;
        assert_eq!(refused["data"]["code"], "no_picture", "{src}");
        assert_eq!(refused["data"]["message"], "this picture cannot be shown");
    }
    host.stop().await;
}

/// The answer to the question the settings of another computer send.
async fn found_at(port: u16) -> Option<Value> {
    let mut question = b"loki:find:1\nabcdefgh".to_vec();
    question.resize(512, 0);
    let asker = tokio::net::UdpSocket::bind("127.0.0.1:0").await.unwrap();
    asker.send_to(&question, ("127.0.0.1", port)).await.unwrap();
    let mut buffer = [0; 1_024];
    let answer = asker.recv_from(&mut buffer);
    let answer = tokio::time::timeout(std::time::Duration::from_millis(500), answer).await;
    let (length, _) = answer.ok()?.ok()?;
    serde_json::from_slice(&buffer[..length]).ok()
}

#[tokio::test]
async fn a_host_is_found_only_while_it_lets_other_devices_in() {
    let folder = tempfile::tempdir().unwrap();
    let host = start(folder.path()).await.unwrap();
    assert_eq!(found_at(host.address().port()).await, None);
    host.stop().await;

    let host = start_on(folder.path(), "0.0.0.0:0").await.unwrap();
    let port = host.address().port();
    let answer = found_at(port).await.unwrap();
    assert_eq!(answer["port"], port);
    assert_eq!(answer["nonce"], "6162636465666768");
    // Whoever asks learns a name and a port, and nothing else.
    let mut told: Vec<_> = answer.as_object().unwrap().keys().collect();
    told.sort();
    assert_eq!(told, ["name", "nonce", "port", "v"]);
    host.stop().await;
    assert_eq!(found_at(port).await, None);
}

/// Asks to look at the screen, sees a kitten there, and repeats what it reads.
async fn sharp_eyed_model() -> (String, std::sync::Arc<std::sync::Mutex<Vec<Value>>>) {
    use axum::{Json, Router, response::IntoResponse, routing::post};
    let asked = std::sync::Arc::<std::sync::Mutex<Vec<Value>>>::default();
    let heard = std::sync::Arc::clone(&asked);
    let reply = move |Json(body): Json<Value>| async move {
        heard.lock().unwrap().push(body.clone());
        if body["stream"] != true {
            return Json(json!({"choices": [{"message": {"content": "a kitten"}}]}))
                .into_response();
        }
        let last = body["messages"].as_array().unwrap().last().unwrap().clone();
        let can_look = body["tools"].to_string().contains("look_at_screen");
        let has_skill = body["tools"].to_string().contains("skill_loki_demo");
        let delta = match last["role"] == "tool" {
            true => json!({"content": last["content"]}),
            false if has_skill => json!({"tool_calls":[{"index":0,"id":"s","function":{
                "name":"skill_loki_demo","arguments":"{}"
            }}]}),
            false if can_look => json!({"tool_calls": [{"index": 0, "id": "a", "function": {
                "name": "look_at_screen", "arguments": "{\"question\":\"what is it\"}"
            }}]}),
            false => json!({"content": "I cannot look"}),
        };
        let delta = json!({"choices": [{"delta": delta}]});
        let end = json!({"choices": [{"delta": {}, "finish_reason": "stop"}]});
        format!("data: {delta}\n\ndata: {end}\n\ndata: [DONE]\n\n").into_response()
    };
    let router = Router::new().route("/v1/chat/completions", post(reply));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, router).await });
    (format!("http://{address}/v1"), asked)
}

#[tokio::test]
async fn installed_skills_need_explicit_approval_and_update_without_restart() {
    let folder = TempDir::new().unwrap();
    let (url, messages) = sharp_eyed_model().await;
    let table = format!("kind = \"openai_compatible\"\nbase_url = \"{url}\"\nmodel = \"m\"");
    HostConfig::load(folder.path()).unwrap();
    HostConfig::replace_table(folder.path(), "model", &table.parse().unwrap()).unwrap();
    let host = start(folder.path()).await.unwrap();
    let (mut owner, _) = Client::connect(&host, OWNER).await;
    let id = owner.new_conversation().await;
    let paired = owner.ask("device.add", json!({"name":"guest"})).await;
    let (mut guest, _) = Client::connect(&host, paired["data"]["token"].as_str().unwrap()).await;
    let read = json!({"action":"tools_read","value":null});
    let before = owner.ask("settings.form", read.clone()).await;
    let rev = &before["data"]["value"]["revision"];
    let change = |previous: &Value, enabled| {
        json!({"action":"tools_save","value":{
            "previous":previous,"catalog":{"skills":[{"name":"loki_demo","description":"test only",
            "enabled":enabled,"body":"SYNTHETIC_SKILL_BODY"}],"servers":[]}
        }})
    };
    for op in [
        read,
        change(rev, true),
        json!({"action":"tools_discover","value":{"url":"http://127.0.0.1:1/mcp"}}),
    ] {
        assert_eq!(
            guest.ask("settings.form", op).await["data"]["code"],
            "forbidden"
        );
    }
    let updated = owner.ask("settings.form", change(rev, true)).await;
    assert_eq!(updated["type"], "settings.form", "{updated}");
    assert_eq!(
        owner.ask("settings.form", change(rev, false)).await["data"]["code"],
        "settings_failed"
    );
    owner.say(&id, "skill-1", "use skill").await;
    let question = tokio::time::timeout(std::time::Duration::from_secs(10), async {
        loop {
            let message = owner.next().await.unwrap();
            let pending = &message["data"]["turn"]["pending"];
            if !pending.is_null() {
                break pending.clone();
            }
        }
    })
    .await
    .expect("a one-time approval");
    assert_eq!(question["name"], "skill_loki_demo");
    assert_eq!(question["may_last"], false);
    assert!(
        !messages
            .lock()
            .unwrap()
            .iter()
            .any(|m| m.to_string().contains("SYNTHETIC_SKILL_BODY"))
    );
    let approval = json!({"turn_id":"skill-1","call_id":question["call_id"],"allow":true});
    assert_eq!(
        guest.ask("turn.approve", approval.clone()).await["data"]["code"],
        "forbidden"
    );
    assert_eq!(owner.ask("turn.approve", approval).await["type"], "ok");
    assert!(
        owner.finished("skill-1").await["reply_text"]
            .to_string()
            .contains("SYNTHETIC_SKILL_BODY")
    );
    let off = change(&updated["data"]["value"]["revision"], false);
    assert_eq!(
        owner.ask("settings.form", off).await["type"],
        "settings.form"
    );
    owner.say(&id, "skill-2", "again").await;
    assert_eq!(
        owner.finished("skill-2").await["reply_text"],
        "I cannot look"
    );
    host.stop().await;
}

#[tokio::test]
async fn the_screen_is_seen_only_as_the_user_shows_it() {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    let folder = TempDir::new().unwrap();
    let (url, asked) = sharp_eyed_model().await;
    let table = format!("kind = \"openai_compatible\"\nbase_url = \"{url}\"\nmodel = \"m\"");
    HostConfig::load(folder.path()).unwrap();
    HostConfig::replace_table(folder.path(), "model", &table.parse().unwrap()).unwrap();
    let host = start(folder.path()).await.unwrap();
    let (mut owner, _) = Client::connect(&host, OWNER).await;
    let conversation = owner.new_conversation().await;

    owner.say(&conversation, "t0", "看我的螢幕").await;
    assert_eq!(owner.finished("t0").await["reply_text"], "I cannot look");

    assert_eq!(owner.ask("screen.offer", Value::Null).await["type"], "ok");
    let mut picture = std::io::Cursor::new(Vec::new());
    image::RgbImage::from_pixel(60, 30, image::Rgb([200, 0, 0]))
        .write_to(&mut picture, image::ImageFormat::Jpeg)
        .unwrap();
    let picture = STANDARD.encode(picture.into_inner());
    for (turn, allow, picture, said) in [
        ("t1", false, Some(&picture), "did not allow"),
        ("t2", true, None, "cannot show its screen"),
        ("t3", true, Some(&"bm8gcGljdHVyZQ==".to_owned()), "error"),
        ("t4", true, Some(&picture), "a kitten"),
    ] {
        owner.say(&conversation, turn, "看我的螢幕").await;
        let pending = loop {
            let message = owner.next().await.expect("a question");
            let pending = &message["data"]["turn"]["pending"];
            if !pending.is_null() {
                break pending.clone();
            }
        };
        assert_eq!(pending["name"], "look_at_screen");
        let looks = || {
            let asked = asked.lock().unwrap();
            let is_look = |body: &&Value| body.to_string().contains("data:image/jpeg");
            asked.iter().filter(is_look).count()
        };
        assert_eq!(looks(), 0, "nothing was shown before the last one");
        let mut answer = json!({"turn_id": turn, "call_id": pending["call_id"], "allow": allow});
        if let Some(picture) = picture {
            answer["picture"] = json!(picture);
        }
        owner.ask("turn.approve", answer).await;
        let reply = owner.finished(turn).await["reply_text"].to_string();
        assert!(reply.contains(said), "{turn}: {reply}");
        let trace = owner.ask("turn.trace", json!({"turn_id": turn})).await;
        assert!(!trace.to_string().contains("/9j/"), "the picture was kept");
    }
    drop(owner);
    host.stop().await;
}

#[tokio::test]
async fn game_chapters_are_fixed_and_imported_once() {
    let folder = TempDir::new().unwrap();
    let host = start(folder.path()).await.unwrap();
    let (mut client, _) = Client::connect(&host, OWNER).await;
    let new_device = client.ask("device.add", json!({"name": "guest"})).await;
    let token = new_device["data"]["token"].as_str().unwrap();
    let (mut guest, _) = Client::connect(&host, token).await;
    let request = json!({"action":"game_memory","value":"hsr"});
    let denied = guest.ask("settings.form", request).await;
    assert_eq!(denied["data"]["code"], "forbidden");
    let import = |notes: Value| json!({"action":"memory_import","value":notes});
    let batch = import(json!([" 偏好中文 ", "偏好中文", "常玩星穹鐵道"]));
    let denied = guest.ask("settings.form", batch.clone()).await;
    assert_eq!(denied["data"]["code"], "forbidden");
    for bad in [
        json!([]),
        json!(["不可部分寫入", " "]),
        json!(["字".repeat(501)]),
        json!(vec!["x"; 101]),
    ] {
        assert_eq!(
            client.ask("settings.form", import(bad)).await["type"],
            "error"
        );
    }
    for expected in [2, 0] {
        let result = client.ask("settings.form", batch.clone()).await;
        assert_eq!(result["data"]["value"]["added"], expected, "{result}");
    }
    // The initial seed already includes these. A client using the old action
    // can restore a deleted group, but cannot create personal memories.
    for (game, notes) in loki_core::knowledge::game_groups() {
        let expected = notes.len();
        assert!(expected > 0);
        let selection = json!({"action":"game_memory","value":game});
        let saved = client.ask("settings.form", selection).await;
        assert_eq!(saved["data"]["value"]["added"], 0, "{saved}");
        assert_eq!(saved["data"]["value"]["skipped"], expected, "{saved}");
    }
    let invalid = json!({"action":"game_memory","value":"../other"});
    let rejected = client.ask("settings.form", invalid).await;
    assert_eq!(rejected["type"], "error");
    let list = client.ask("memory.list", Value::Null).await;
    let facts = list["data"]["items"].as_array().unwrap();
    assert_eq!(facts.len(), 2);
    let fact = facts
        .iter()
        .find(|item| item["text"] == "常玩星穹鐵道")
        .unwrap();
    let move_note = json!({"action":"knowledge_move","value":fact["id"]});
    let knowledge = json!({"action":"knowledge_list","value":{"query":"","offset":0}});
    for denied in [
        move_note.clone(),
        knowledge.clone(),
        json!({"action":"knowledge_import","value":["非管理員"]}),
        json!({"action":"knowledge_remove","value":"a"}),
    ] {
        assert_eq!(
            guest.ask("settings.form", denied).await["data"]["code"],
            "forbidden"
        );
    }
    let initial = client.ask("settings.form", knowledge.clone()).await;
    let items = initial["data"]["value"]["items"].as_array().unwrap();
    for source in [
        "hsr",
        "genshin",
        "hsr-portraits",
        "hsr-draws",
        "genshin-draws",
    ] {
        assert!(
            items.iter().any(|note| note["source"] == source),
            "{source}"
        );
    }
    let hsr = items.iter().find(|row| row["source"] == "hsr").unwrap();
    let delete = json!({"action":"knowledge_remove","value":hsr["id"]});
    assert_eq!(
        client.ask("settings.form", delete).await["data"]["value"]["removed"],
        true
    );
    assert_eq!(
        client.ask("memory.list", Value::Null).await["data"]["items"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    let restore = json!({"action":"game_knowledge","value":"hsr"});
    assert_eq!(
        client.ask("settings.form", restore).await["data"]["value"]["added"],
        1
    );
    assert_eq!(
        client.ask("settings.form", move_note).await["data"]["value"]["moved"],
        true
    );
    let personal = client.ask("memory.list", Value::Null).await;
    assert_eq!(personal["data"]["items"].as_array().unwrap().len(), 1);
    assert_eq!(personal["data"]["items"][0]["text"], "偏好中文");
    let result = client.ask("settings.form", knowledge).await;
    assert!(
        result["data"]["value"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["text"] == "常玩星穹鐵道")
    );
    host.stop().await;
}

#[tokio::test]
async fn knowledge_survives_restarting_with_memories_disabled() {
    let folder = TempDir::new().unwrap();
    let path = folder.path();
    choose_storage(path);
    HostConfig::replace_table(path, "memory", &toml::from_str("kind='off'").unwrap()).unwrap();
    let host = start(path).await.unwrap();
    let (mut app, _) = Client::connect(&host, OWNER).await;
    let form = |action: &str, value: Value| json!({"action":action,"value":value});
    let add = form(
        "knowledge_import",
        json!([" 霓虹船塢在北側 ", "霓虹船塢在北側"]),
    );
    let saved = app.ask("settings.form", add).await;
    assert_eq!(saved["data"]["value"]["added"], 1, "{saved}");
    assert_eq!(saved["data"]["value"]["skipped"], 1);
    let bad = form("knowledge_import", json!(["霓虹船塢勿儲存", "  "]));
    assert_eq!(app.ask("settings.form", bad).await["type"], "error");
    let query = form("knowledge_list", json!({"query":"霓虹船塢","offset":0}));
    let list = app.ask("settings.form", query.clone()).await;
    let row = &list["data"]["value"]["items"][0];
    assert_eq!(row["text"], "霓虹船塢在北側");
    assert!(
        !list["data"]["value"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|i| i["text"] == "霓虹船塢勿儲存")
    );
    let id = row["id"].clone();
    let personal = app.ask("memory.list", Value::Null).await;
    assert!(personal["data"]["items"].as_array().unwrap().is_empty());
    drop(app);
    host.stop().await;
    let host = start(path).await.unwrap();
    let (mut app, _) = Client::connect(&host, OWNER).await;
    let list = app.ask("settings.form", query.clone()).await;
    assert_eq!(list["data"]["value"]["items"][0]["id"], id);
    let delete = form("knowledge_remove", id);
    assert_eq!(
        app.ask("settings.form", delete).await["data"]["value"]["removed"],
        true
    );
    let list = app.ask("settings.form", query).await;
    assert!(
        !list["data"]["value"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|i| i["text"] == "霓虹船塢在北側")
    );
    host.stop().await;
}

#[tokio::test]
async fn owner_can_archive_a_remark_and_control_recall_across_restarts() {
    let folder = TempDir::new().unwrap();
    let host = start(folder.path()).await.unwrap();
    let (mut client, _) = Client::connect(&host, OWNER).await;
    let read = json!({"action":"remark_memory","value":null});
    let change = |on: bool| json!({"action":"remark_memory","value":{"previous":!on,"enabled":on}});
    let initial = client.ask("settings.form", read.clone()).await;
    assert_eq!(initial["data"]["value"]["enabled"], false);
    let said = client
        .ask(
            "conversation.remark",
            json!({
                "turn_id":"remark-1234567890abcdef1234567890abcdef","text":"看見熱氣球"
            }),
        )
        .await;
    assert_eq!(said["type"], "turn.status", "{said}");
    let saved = client.ask("settings.form", change(true)).await;
    assert_eq!(saved["data"]["value"]["enabled"], true);
    host.stop().await;

    let host = start(folder.path()).await.unwrap();
    let (mut client, _) = Client::connect(&host, OWNER).await;
    let current = client.ask("settings.form", read).await;
    assert_eq!(current["data"]["value"]["enabled"], true);
    let off = client.ask("settings.form", change(false)).await;
    assert_eq!(off["data"]["value"]["enabled"], false);
    assert!(
        !HostConfig::look(folder.path())
            .unwrap()
            .reply
            .remember_remarks
    );
    let list = client.ask("conversation.list", Value::Null).await;
    assert!(
        list["data"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["title"] == "主動搭話")
    );
    host.stop().await;
}

#[tokio::test]
async fn compression_is_persistent_for_the_owner_and_rejects_invalid_thresholds() {
    let folder = TempDir::new().unwrap();
    let host = start(folder.path()).await.unwrap();
    let (mut client, _) = Client::connect(&host, OWNER).await;
    let read = json!({"action":"context_compression","value":null});
    let original = client.ask("settings.form", read.clone()).await;
    let before = &original["data"]["value"];
    assert_eq!(before, &json!({"enabled":true,"threshold":80}));
    for threshold in [0, 49, 96, 120, 65] {
        let value = json!({"action":"context_compression","value":{"previous":before,"next":{"enabled":false,"threshold":threshold}}});
        let result = client.ask("settings.form", value).await;
        if threshold == 65 {
            assert_eq!(result["data"]["value"]["enabled"], false);
        } else {
            assert_eq!(result["data"]["code"], "settings_failed");
        }
    }
    host.stop().await;
    let host = start(folder.path()).await.unwrap();
    let (mut client, _) = Client::connect(&host, OWNER).await;
    assert_eq!(
        client.ask("settings.form", read).await["data"]["value"],
        json!({"enabled":false,"threshold":65})
    );
    host.stop().await;
}
