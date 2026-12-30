use super::*;
use loki_core::{
    DreamError, Dreamer, Engine, EngineSettings, Memories, Parts, Store, memory::MemoryError,
};
use loki_providers::{HeuristicCounter, Lexical, RecentMessages, Scripted};
use loki_stores::Sqlite;
use serde_json::json;

fn save(previous: u32, reserve_mb: u32) -> Command {
    Command::Save {
        previous,
        reserve_mb,
    }
}

#[tokio::test]
async fn separate_profiles_survive_restart_and_use_measured_free_including_zero() {
    let folder = tempfile::tempdir().unwrap();
    let local = Budget::open(folder.path(), Side::Desktop);
    let server = Budget::open(folder.path(), Side::Server);
    assert!(local.check().await.is_ok());
    assert!(server.check().await.is_ok());
    assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 0);
    local.apply(save(0, 475)).await.unwrap();
    server.apply(save(0, 512)).await.unwrap();
    let local = Budget::open(folder.path(), Side::Desktop);
    let server = Budget::open(folder.path(), Side::Server);
    assert_eq!(local.snapshot(None).reserve_mb, 475);
    assert!(local.check().await.is_ok(), "equality is admitted");
    assert!(local.snapshot(Some(0)).reason.unwrap().contains("本機"));
    assert!(local.snapshot(None).reason.is_none(), "unknown is not zero");
    // Total minus used is 692. The driver actually reports only 475 MiB free.
    let reason = server.check().await.unwrap_err();
    assert!(reason.contains("伺服器") && reason.contains("475") && reason.contains("512"));
    assert!(server.snapshot(Some(600)).reason.is_none());
    assert!(server.apply(save(0, 99)).await.is_err());
    assert!(server.apply(save(512, MAX_MB + 1)).await.is_err());
    assert_eq!(
        server.apply(Command::Read {}).await.unwrap().reserve_mb,
        512
    );
    server.apply(save(512, 0)).await.unwrap();
    assert!(server.check().await.is_ok());
    assert!(!folder.path().join("config.toml").exists());
}

#[test]
fn a_peer_cannot_supply_a_target_or_a_measurement() {
    for value in [
        json!({"op":"read", "side":"desktop"}),
        json!({"op":"save", "previous":0, "reserve_mb":10, "free_mb":20}),
        json!({"op":"save", "previous":0, "reserve_mb":-1}),
        json!({"op":"save", "previous":0, "reserve_mb":0.5}),
    ] {
        assert!(serde_json::from_value::<Command>(value).is_err());
    }
}

#[tokio::test]
async fn a_missing_counter_is_cached_across_concurrent_frames() {
    use std::sync::atomic::AtomicUsize;
    static CALLS: AtomicUsize = AtomicUsize::new(0);
    let meter = Meter::new(|| {
        CALLS.fetch_add(1, Ordering::Relaxed);
        None
    });
    assert_eq!(tokio::join!(meter.free_mb(), meter.free_mb()), (None, None));
    assert_eq!(meter.free_mb().await, None);
    assert_eq!(CALLS.load(Ordering::Relaxed), 1);
}

#[tokio::test]
async fn indexing_and_dreams_can_retry_while_interactive_memory_still_works() {
    let folder = tempfile::tempdir().unwrap();
    let budget = Budget::open(folder.path(), Side::Server);
    budget.apply(save(0, 600)).await.unwrap();
    let store: Arc<dyn Store> = Arc::new(Sqlite::in_memory().unwrap());
    let memories = Arc::new(
        Memories::new(store.clone(), Arc::new(Lexical), 6).with_background_budget(budget.clone()),
    );
    memories.import_facts(&["strawberry".into()]).await.unwrap();
    assert!(matches!(memories.catch_up().await, Err(MemoryError::Busy)));
    memories.remember("chocolate").await.unwrap();
    assert_eq!(
        memories.recall("chocolate").await.unwrap()[0].text,
        "chocolate"
    );
    budget.apply(save(600, 0)).await.unwrap();
    memories.catch_up().await.unwrap();
    assert_eq!(
        memories.recall("strawberry").await.unwrap()[0].text,
        "strawberry"
    );

    budget.apply(save(0, 600)).await.unwrap();
    // Two distinct memories require a real consolidation response. The
    // default chat script echoes the request instead of returning a verdict.
    let model = Arc::new(
        Scripted::from_script(
            toml::from_str("").unwrap(),
            "[[reply]]\ntext = 'NONE'\nfirst_token_ms = 0\ndelta_ms = 0",
        )
        .unwrap(),
    );
    let engine = Engine::new(
        Parts {
            store,
            model: model.clone(),
            context: Arc::new(RecentMessages::new(Box::new(HeuristicCounter))),
            tools: vec![],
            memories: Some(memories),
            guard: None,
            dreamer: Some(Dreamer {
                model,
                after: Duration::from_secs(60),
            }),
        },
        EngineSettings {
            system_prompt: String::new(),
            components: false,
        },
    );
    assert!(matches!(engine.dream().await, Err(DreamError::Busy)));
    assert!(engine.store().last_dream().await.unwrap().is_none());
    budget.apply(save(600, 0)).await.unwrap();
    engine.dream().await.unwrap();
    assert!(engine.store().last_dream().await.unwrap().is_some());
    engine.shut_down().await;
}
