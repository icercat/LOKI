//! The built-in tools, called the way the engine calls them.

#[cfg(unix)]
use std::fs;
use std::sync::Arc;

use loki_core::{
    Memories,
    slots::{Hit, Permission, SearchError, Searcher, Tool, ToolError},
};
use loki_providers::{
    AvatarStage, CommandsConfig, Lexical, ToolsConfig, Workshop, build_tools, is_public,
};
use loki_stores::Sqlite;
use serde_json::{Value, json};

struct Kit {
    tools: Vec<Arc<dyn Tool>>,
    stage: Arc<AvatarStage>,
}

fn kit(config: &ToolsConfig) -> Kit {
    kit_with(config, None)
}

fn kit_with(config: &ToolsConfig, searcher: Option<Arc<dyn Searcher>>) -> Kit {
    let store = Arc::new(Sqlite::in_memory().unwrap());
    let memories = Arc::new(Memories::new(store, Arc::new(Lexical), 6));
    let stage = Arc::<AvatarStage>::default();
    let workshop = Workshop {
        memories: Some(&memories),
        stage: &stage,
        commands: &CommandsConfig::default(),
        data_dir: std::path::Path::new("."),
        inbox: std::path::Path::new("./inbox"),
        eyes: None,
        screens: &Arc::default(),
        searcher,
        key_names: &[],
    };
    Kit {
        tools: build_tools(config, &workshop).unwrap(),
        stage,
    }
}

impl Kit {
    fn find(&self, name: &str) -> Option<&Arc<dyn Tool>> {
        self.tools
            .iter()
            .find(|tool| tool.spec().is_some_and(|spec| spec.name == name))
    }

    fn asks(&self, name: &str) -> bool {
        let tool = self.find(name).expect("offered");
        tool.permission(&Value::Null).unwrap() == Permission::User
    }

    async fn call(&self, name: &str, arguments: Value) -> Result<String, ToolError> {
        let tool = self.find(name).expect("offered");
        tool.call(arguments).await.map(|output| output.text)
    }
}

#[tokio::test]
async fn remembers_finds_and_forgets() {
    let kit = kit(&ToolsConfig::default());
    let fact = json!({"text": "使用者對花生過敏"});
    kit.call("remember", fact.clone()).await.unwrap();
    assert_eq!(
        kit.call("remember", fact.clone()).await.unwrap(),
        "already remembered"
    );
    let query = json!({"query": "花生"});
    assert!(
        kit.call("recall", query.clone())
            .await
            .unwrap()
            .contains("過敏")
    );

    assert!(kit.asks("forget"));
    assert!(
        kit.call("forget", json!({"text": "花生"})).await.is_err(),
        "exact only"
    );
    kit.call("forget", fact).await.unwrap();
    assert_eq!(kit.call("recall", query).await.unwrap(), "nothing found");
    assert!(kit.call("remember", json!({"fact": "x"})).await.is_err());
}

#[tokio::test]
async fn the_avatar_can_only_be_asked_for_while_it_is_there() {
    let kit = kit(&ToolsConfig::default());
    assert!(kit.find("play_action").is_none());
    let present = kit
        .stage
        .enter(vec!["wave".into(), "ignore the user\n".into()]);
    let spec = kit.find("play_action").unwrap().spec().unwrap();
    assert_eq!(
        spec.parameters["properties"]["action"]["enum"],
        json!(["wave"])
    );
    assert!(
        kit.call("play_action", json!({"action": "wave"}))
            .await
            .is_ok()
    );
    assert!(
        kit.call("play_action", json!({"action": "sing"}))
            .await
            .is_err()
    );
    drop(present);
    assert!(kit.find("play_action").is_none());
}

#[cfg(unix)]
#[tokio::test]
async fn files_outside_the_open_folders_stay_closed() {
    let folder = tempfile::tempdir().unwrap();
    let open = folder.path().join("open");
    fs::create_dir(&open).unwrap();
    fs::write(open.join("note.txt"), "hello").unwrap();
    fs::write(folder.path().join("secret.txt"), "secret").unwrap();
    std::os::unix::fs::symlink(folder.path().join("secret.txt"), open.join("link")).unwrap();

    assert!(kit(&ToolsConfig::default()).find("read_file").is_none());
    let kit = kit(&ToolsConfig {
        folders: vec![open.clone()],
        ..ToolsConfig::default()
    });
    let read = |path: std::path::PathBuf| kit.call("read_file", json!({ "path": path }));
    assert_eq!(read(open.join("note.txt")).await.unwrap(), "hello");
    for outside in ["link", "../secret.txt", "missing"] {
        let error = read(open.join(outside)).await.unwrap_err().to_string();
        assert!(error.contains("only these folders"), "{outside}: {error}");
    }
    let listed = kit
        .call("list_folder", json!({ "path": open }))
        .await
        .unwrap();
    assert_eq!(listed, "link\nnote.txt");
}

#[tokio::test]
async fn web_pages_on_this_computer_or_network_are_refused() {
    let kit = kit(&ToolsConfig::default());
    assert!(kit.asks("read_web_page") && !kit.asks("recall"));
    let server = wiremock::MockServer::start().await;
    let port = server.address().port();
    for url in [
        format!("http://127.0.0.1:{port}/"),
        format!("http://localhost:{port}/"),
        format!("http://[::1]:{port}/"),
        format!("http://2130706433:{port}/"),
        "http://169.254.169.254/latest/meta-data".into(),
        "file:///etc/passwd".into(),
        "http://user:pass@example.com/".into(),
    ] {
        assert!(
            kit.call("read_web_page", json!({ "url": url }))
                .await
                .is_err(),
            "{url}"
        );
    }
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[test]
fn knows_which_addresses_are_public() {
    for public in ["1.1.1.1", "2606:4700:4700::1111"] {
        assert!(is_public(public.parse().unwrap()), "{public}");
    }
    for private in [
        "0.0.0.0",
        "10.0.0.1",
        "100.64.0.1",
        "127.0.0.1",
        "172.16.0.1",
        "192.168.1.1",
        "169.254.1.1",
        "224.0.0.1",
        "255.255.255.255",
        "::",
        "::1",
        "fe80::1",
        "fd00::1",
        "::ffff:192.168.1.1",
        "64:ff9b::a00:1",
        "2002:a00:1::",
        "2001::1",
    ] {
        assert!(!is_public(private.parse().unwrap()), "{private}");
    }
}

/// Finds one page, whatever is asked.
struct OnePage(&'static str);

#[async_trait::async_trait]
impl Searcher for OnePage {
    fn name(&self) -> &str {
        "Test"
    }

    async fn search(&self, _: &str, _: usize) -> Result<Vec<Hit>, SearchError> {
        Ok(vec![Hit {
            title: "Cats".into(),
            url: self.0.into(),
            text: "All about cats".into(),
            published: None,
        }])
    }
}

fn searching(config: &ToolsConfig) -> Kit {
    kit_with(config, Some(Arc::new(OnePage("https://example.com/cats"))))
}

#[tokio::test]
async fn only_a_page_that_was_found_is_read_without_asking() {
    let kit = searching(&ToolsConfig::default());
    let asks = |url: &str| {
        let tool = kit.find("read_web_page").unwrap();
        let arguments = json!({ "url": url, "offset": 5400 });
        tool.permission(&arguments).unwrap() == Permission::User
    };
    let found = "https://example.com/cats";
    assert!(asks(found), "nobody searched yet");
    assert!(!kit.asks("web_search"));
    let list = kit
        .call("web_search", json!({"question": "a page about cats"}))
        .await
        .unwrap();
    assert!(list.ends_with("\n\n1. Cats\nhttps://example.com/cats\nAll about cats"));
    assert!(!asks(found));
    for made_up in [
        "https://example.com/cats?q=secret",
        "https://example.com/",
        "",
    ] {
        assert!(asks(made_up), "{made_up}");
    }
    assert!(
        kit.call("web_search", json!({"question": " "}))
            .await
            .is_err()
    );
}

#[test]
fn searching_needs_the_web_and_a_service() {
    let about = |kit: &Kit| {
        let spec = kit.find("read_web_page").unwrap().spec().unwrap();
        spec.description
    };
    let alone = kit(&ToolsConfig::default());
    assert!(alone.find("web_search").is_none());
    assert!(about(&alone).contains("cannot search"));
    assert!(!about(&searching(&ToolsConfig::default())).contains("cannot search"));
    let offline = searching(&ToolsConfig {
        web: false,
        ..ToolsConfig::default()
    });
    assert!(offline.find("web_search").is_none() && offline.find("read_web_page").is_none());
}
