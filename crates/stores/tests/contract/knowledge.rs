use super::{Database, accept, finish, known, merge, remember};
use loki_core::{
    Store, StoreError,
    store::{NewChange, NewMemory, Vector},
};
use loki_protocol::TurnStatus;

async fn exchange(store: &dyn Store, text: &str) -> (String, String) {
    let conversation = store.create_conversation().await.unwrap();
    let turn = accept(store, &conversation.id, text).await;
    finish(store, &turn, TurnStatus::Completed, "ok").await;
    let memory = store
        .add_memory(&NewMemory {
            text,
            turn_id: Some(&turn.id),
            vector: Some(Vector {
                embedder: "personal",
                values: &[0.5, 0.75],
            }),
        })
        .await
        .unwrap()
        .unwrap();
    (conversation.id, memory.id)
}

#[tokio::test]
async fn knowledge_is_durable_without_an_embedder_and_deduplicates_exact_text() {
    for database in Database::each() {
        let store = database.open().await;
        assert!(store.knowledge().await.unwrap().is_empty());
        let notes = ["一", "一", "二", "二 "].map(str::to_owned);
        assert_eq!(store.add_knowledge("book", &notes).await.unwrap(), 3);
        assert_eq!(store.add_knowledge("later", &notes).await.unwrap(), 0);
        assert_eq!(store.add_knowledge("empty", &[]).await.unwrap(), 0);
        let rows = store.knowledge().await.unwrap();
        assert_eq!(rows.len(), 3);
        assert!(rows.iter().all(|r| r.source == "book" && r.created_at > 0));
        assert!(store.memories().await.unwrap().is_empty());
        drop(store);
        let store = database.open().await;
        assert_eq!(store.knowledge().await.unwrap(), rows);
        let id = remember(&*store, &rows[0].text).await;
        assert!(!store.remove_knowledge(&id).await.unwrap());
        assert!(store.remove_knowledge(&rows[0].id).await.unwrap());
        assert!(!store.remove_knowledge(&rows[0].id).await.unwrap());
        assert_eq!(store.memories().await.unwrap()[0].id, id);
        store.delete_memory(&id).await.unwrap();
        assert_eq!(store.knowledge().await.unwrap(), rows[1..]);
    }
}

#[tokio::test]
async fn only_visible_facts_move_and_a_duplicate_keeps_its_original_source() {
    for database in Database::each() {
        let store = database.open().await;
        let (conversation, turn_memory) = exchange(&*store, "同一段文字").await;
        let original = store.memories().await.unwrap();
        assert!(
            !store
                .move_to_knowledge(&turn_memory, "memory")
                .await
                .unwrap()
        );
        let gone = remember(&*store, "gone").await;
        store.delete_memory(&gone).await.unwrap();
        assert!(!store.move_to_knowledge(&gone, "memory").await.unwrap());
        assert!(store.knowledge().await.unwrap().is_empty());

        let fact = remember(&*store, "同一段文字").await;
        assert!(store.move_to_knowledge(&fact, "first").await.unwrap());
        assert!(!store.move_to_knowledge(&fact, "again").await.unwrap());
        let duplicate = remember(&*store, "同一段文字").await;
        assert!(store.move_to_knowledge(&duplicate, "other").await.unwrap());
        assert_eq!(store.memories().await.unwrap(), original);
        store.delete_conversation(&conversation).await.unwrap();
        let rows = store.knowledge().await.unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].text, "同一段文字");
        assert_eq!(rows[0].source, "first");
        assert_ne!(rows[0].id, fact);
    }
}

#[tokio::test]
async fn moving_a_merge_preserves_its_originals_and_cleans_dream_links() {
    for database in Database::each() {
        let store = database.open().await;
        let a = remember(&*store, "a").await;
        let b = remember(&*store, "b").await;
        let c = remember(&*store, "c").await;
        let originals = store.memories().await.unwrap();
        store
            .save_dream(0, &[merge("ab", &[&a, &b])])
            .await
            .unwrap();
        assert!(!store.move_to_knowledge(&a, "stale").await.unwrap());
        let merged = store.dream_changes(10).await.unwrap().remove(0);
        let conflict = NewChange::Conflict {
            one: c,
            other: merged.memory.id.clone(),
            why: "different".into(),
        };
        store.save_dream(1, &[conflict]).await.unwrap();
        assert!(!store.kept_apart().await.unwrap().is_empty());
        assert!(
            store
                .move_to_knowledge(&merged.memory.id, "memory")
                .await
                .unwrap()
        );
        assert_eq!(store.memories().await.unwrap(), originals);
        assert!(store.kept_apart().await.unwrap().is_empty());
        assert!(store.dream_changes(10).await.unwrap().is_empty());
        assert!(matches!(
            store.undo_change(&merged.id).await,
            Err(StoreError::NotFound)
        ));
        let rows = store.knowledge().await.unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].text, "ab");
        assert_eq!(rows[0].created_at, merged.memory.created_at);
    }
}

#[tokio::test]
async fn seed_migrates_only_exact_game_facts_once_even_after_every_note_is_deleted() {
    for database in Database::each() {
        let store = database.open().await;
        let (conversation, _) = exchange(&*store, "Map").await;
        let personal = store.memories().await.unwrap();
        for fact in ["Map", "Map", "map", "Map ", "my Map", "personal"] {
            remember(&*store, fact).await;
        }
        store
            .add_knowledge("mine", &["personal".into(), "Map".into()])
            .await
            .unwrap();
        let groups = [
            ("game A".into(), vec!["Map".into(), "Boss".into()]),
            ("game B".into(), vec!["Boss".into(), "Items".into()]),
        ];
        store.seed_knowledge(&groups).await.unwrap();
        assert_eq!(
            known(&*store).await,
            ["Map", "Map ", "map", "my Map", "personal"]
        );
        assert!(store.memories().await.unwrap().contains(&personal[0]));
        let rows = store.knowledge().await.unwrap();
        assert_eq!(rows.len(), 4);
        for (text, source) in [("Map", "mine"), ("Boss", "game A"), ("Items", "game B")] {
            assert!(rows.iter().any(|r| r.text == text && r.source == source));
        }
        for row in &rows {
            assert!(store.remove_knowledge(&row.id).await.unwrap());
        }
        let later = remember(&*store, "Boss").await;
        drop(store);
        let reopened = database.open().await;
        reopened.seed_knowledge(&groups).await.unwrap();
        assert!(reopened.knowledge().await.unwrap().is_empty());
        assert!(
            reopened
                .memories()
                .await
                .unwrap()
                .iter()
                .any(|m| m.id == later)
        );
        assert_eq!(reopened.turns(&conversation).await.unwrap().len(), 1);
    }
}

#[tokio::test]
async fn a_failed_import_or_move_rolls_back_including_the_seed_marker() {
    for database in Database::each() {
        let store = database.open().await;
        let id = remember(&*store, "game").await;
        let bad = ["first".into(), "invalid\0text".into()];
        assert!(store.add_knowledge("mine", &bad).await.is_err());
        assert!(store.move_to_knowledge(&id, "bad\0source").await.is_err());
        let groups = [
            ("game notes".into(), vec!["game".into()]),
            ("invalid".into(), bad.to_vec()),
        ];
        assert!(store.seed_knowledge(&groups).await.is_err());
        assert_eq!(known(&*store).await, ["game"]);
        assert!(store.knowledge().await.unwrap().is_empty());
        store.seed_knowledge(&groups[..1]).await.unwrap();
        assert_eq!(store.knowledge().await.unwrap()[0].text, "game");
        assert!(store.memories().await.unwrap().is_empty());
    }
}

#[tokio::test]
async fn moving_a_dream_fact_leaves_the_quoted_turn_in_its_conversation() {
    for database in Database::each() {
        let store = database.open().await;
        let conversation = store.create_conversation().await.unwrap();
        let turn = accept(&*store, &conversation.id, "use the map").await;
        finish(&*store, &turn, TurnStatus::Completed, "ok").await;
        let change = NewChange::Add {
            text: "map".into(),
            turn_id: turn.id.clone(),
            quote: "use the map".into(),
            at: turn.created_at,
        };
        store.save_dream(turn.created_at, &[change]).await.unwrap();
        let fact = store.dream_changes(1).await.unwrap().remove(0).memory;
        assert!(store.move_to_knowledge(&fact.id, "memory").await.unwrap());
        assert!(store.dream_changes(10).await.unwrap().is_empty());
        assert_eq!(store.said_since(0, 1).await.unwrap()[0].text, "use the map");
        store.delete_conversation(&conversation.id).await.unwrap();
        assert_eq!(store.knowledge().await.unwrap()[0].text, "map");
    }
}

#[tokio::test]
async fn two_connections_cannot_double_count_an_import_or_move_the_same_fact_twice() {
    for database in Database::each() {
        let a = database.open().await;
        let b = database.open().await;
        let texts = vec!["攻略".into(), "攻略".into(), "資料".into()];
        let (first, second) =
            tokio::join!(a.add_knowledge("a", &texts), b.add_knowledge("b", &texts));
        assert_eq!(first.unwrap() + second.unwrap(), 2);
        let id = remember(&*a, "另外一筆").await;
        let (first, second) =
            tokio::join!(a.move_to_knowledge(&id, "a"), b.move_to_knowledge(&id, "b"));
        assert_ne!(first.unwrap(), second.unwrap());
        assert_eq!(a.knowledge().await.unwrap().len(), 3);
        assert!(b.memories().await.unwrap().is_empty());
    }
}
