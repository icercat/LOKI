//! Every adapter must pass these. PostgreSQL is tested when
//! `LOKI_TEST_DATABASE_URL` is set; each test gets a schema of its own.

use std::sync::Arc;

use loki_core::{
    Store, StoreError, new_id,
    slots::Role,
    store::{NewChange, NewMemory, NewTurn, Outcome, Vector, fail_unfinished, pair},
};
use loki_protocol::{
    DreamKind, DreamReport, ErrorKind, Stage, StepDetail, ToolRequest, TurnError, TurnStatus,
    TurnView, Usage,
};
use loki_stores::{Postgres, StorageConfig, open_store};
use tempfile::TempDir;

#[path = "contract/knowledge.rs"]
mod knowledge;

struct Database {
    config: StorageConfig,
    folder: TempDir,
}

impl Database {
    fn each() -> Vec<Self> {
        let mut configs = vec![StorageConfig::Sqlite {}];
        if std::env::var("LOKI_TEST_DATABASE_URL").is_ok() {
            configs.push(StorageConfig::Postgres {
                url_env: "LOKI_TEST_DATABASE_URL".into(),
                schema: format!("test_{}", new_id().replace('-', "")),
            });
        }
        configs
            .into_iter()
            .map(|config| Self {
                config,
                folder: TempDir::new().unwrap(),
            })
            .collect()
    }

    async fn open(&self) -> Arc<dyn Store> {
        open_store(&self.config, self.folder.path(), &|name| {
            std::env::var(name).ok()
        })
        .await
        .unwrap()
    }
}

async fn accept(store: &dyn Store, conversation: &str, text: &str) -> TurnView {
    let accepted = store
        .accept_turn(&NewTurn {
            turn_id: &new_id(),
            conversation_id: conversation,
            text,
            device: "test",
        })
        .await
        .unwrap();
    assert!(accepted.is_new);
    accepted.turn
}

async fn finish(store: &dyn Store, turn: &TurnView, status: TurnStatus, reply: &str) -> TurnView {
    let error = (status == TurnStatus::Failed).then(|| TurnError {
        kind: ErrorKind::Interrupted,
        stage: Stage::Stream,
        detail: "cut".into(),
    });
    let outcome = Outcome {
        status,
        reply,
        error: error.as_ref(),
        usage: Some(Usage {
            prompt_tokens: 7,
            output_tokens: 3,
        }),
    };
    let step = StepDetail::Cancelled {
        stage: Stage::Stream,
        reasoning: String::new(),
    };
    store.finish_turn(&turn.id, &outcome, step).await.unwrap().0
}

#[tokio::test]
async fn a_turn_is_kept_whole_and_survives_reopening() {
    for database in Database::each() {
        let store = database.open().await;
        let conversation = store.create_conversation().await.unwrap();
        assert_eq!(
            store.create_conversation().await.unwrap().id,
            conversation.id,
            "an unused conversation is reused"
        );
        let turn = accept(&*store, &conversation.id, "帶傘 🙂").await;
        assert_eq!((turn.position, turn.attempt), (0, 1));
        assert_eq!(turn.status, TurnStatus::Queued);
        assert_eq!(
            store.next_queued(&conversation.id).await.unwrap(),
            Some(turn.clone())
        );

        store
            .set_status(&turn.id, TurnStatus::Streaming)
            .await
            .unwrap();
        store.save_partial(&turn.id, "好").await.unwrap();
        assert_eq!(store.turn(&turn.id).await.unwrap().reply_text, "好");
        let step = store
            .add_step(&turn, StepDetail::FirstToken { reasoning: false })
            .await
            .unwrap();
        assert_eq!(step.seq, 1);
        let done = finish(&*store, &turn, TurnStatus::Completed, "好的").await;
        assert_eq!(done.reply_text, "好的");
        assert_eq!(done.usage.unwrap().prompt_tokens, 7);
        assert!(done.finished_at.is_some());
        drop(store);

        let store = database.open().await;
        assert_eq!(store.turns(&conversation.id).await.unwrap(), [done]);
        let trace = store.trace(&turn.id).await.unwrap();
        assert_eq!(trace.iter().map(|s| s.seq).collect::<Vec<_>>(), [0, 1, 2]);
        assert_eq!(trace[1], step);
        let kept = store.conversation(&conversation.id).await.unwrap();
        assert_eq!(kept.title, "帶傘 🙂");
        assert!(kept.updated_at >= conversation.updated_at);
        assert!(store.next_queued(&conversation.id).await.unwrap().is_none());
    }
}

#[tokio::test]
async fn proactive_remarks_are_indexed_only_by_request_and_never_treated_as_user_facts() {
    for database in Database::each() {
        let store = database.open().await;
        let ordinary = store.create_conversation().await.unwrap();
        let first = store
            .append_remark("remark-a", "desk", "好球")
            .await
            .unwrap();
        assert!(first.is_new);
        let thread = first.turn.conversation_id;
        assert_ne!(thread, ordinary.id);
        assert_eq!(store.conversation(&thread).await.unwrap().title, "主動搭話");
        let repeat = store
            .append_remark("remark-a", "desk", "好球")
            .await
            .unwrap();
        assert!(!repeat.is_new);
        let second = store
            .append_remark("remark-b", "desk", "又進了")
            .await
            .unwrap();
        assert_eq!(second.turn.conversation_id, thread);
        assert_eq!(second.turn.position, 1);
        assert!(store.next_queued(&thread).await.unwrap().is_none());
        drop(store);
        let store = database.open().await;
        assert_eq!(store.turns(&thread).await.unwrap().len(), 2);
        let question = accept(&*store, &thread, "剛才怎麼了？").await;
        let history = store
            .history_before(&thread, question.position)
            .await
            .unwrap();
        assert_eq!(history[1].content, "好球");
        assert_eq!(history[3].content, "又進了");
        finish(&*store, &question, TurnStatus::Completed, "進了兩球").await;
        assert!(store.unremembered(10, false).await.unwrap().is_empty());
        assert_eq!(store.unremembered(10, true).await.unwrap().len(), 3);
        assert!(store.said_since(0, 10).await.unwrap().is_empty());
        store.delete_conversation(&thread).await.unwrap();
        let fresh = store
            .append_remark("remark-c", "desk", "新的一局")
            .await
            .unwrap();
        assert_ne!(fresh.turn.conversation_id, thread);
        assert_eq!(fresh.turn.position, 0);
    }
}

#[tokio::test]
async fn only_finished_replies_are_remembered_in_order() {
    for database in Database::each() {
        let store = database.open().await;
        let id = store.create_conversation().await.unwrap().id;
        let first = accept(&*store, &id, "a").await;
        let second = accept(&*store, &id, "b").await;
        let third = accept(&*store, &id, "c").await;
        finish(&*store, &first, TurnStatus::Completed, "A").await;
        finish(&*store, &second, TurnStatus::Failed, "half").await;
        let history = store.history_before(&id, third.position).await.unwrap();
        let history: Vec<_> = history
            .iter()
            .map(|m| (m.role, m.content.as_str()))
            .collect();
        assert_eq!(
            history,
            [(Role::User, "a"), (Role::Assistant, "A"), (Role::User, "b")]
        );
    }
}

#[tokio::test]
async fn retries_and_repeats_follow_the_rules() {
    for database in Database::each() {
        let store = database.open().await;
        let id = store.create_conversation().await.unwrap().id;
        let turn = accept(&*store, &id, "a").await;
        let again = store
            .accept_turn(&NewTurn {
                turn_id: &turn.id,
                conversation_id: &id,
                text: "a",
                device: "test",
            })
            .await
            .unwrap();
        assert!(!again.is_new && again.turn == turn);

        let retry = async |of: &str| store.accept_retry(&new_id(), of, "test").await;
        let refused = |result: Result<_, StoreError>| {
            assert!(matches!(result.err(), Some(StoreError::NotRetryable)));
        };
        refused(retry(&turn.id).await);
        finish(&*store, &turn, TurnStatus::Failed, "").await;
        let second = retry(&turn.id).await.unwrap().turn;
        assert_eq!((second.position, second.attempt), (0, 2));
        assert_eq!(second.user_text, "a");
        finish(&*store, &second, TurnStatus::Cancelled, "").await;
        refused(retry(&turn.id).await);
        accept(&*store, &id, "b").await;
        refused(retry(&second.id).await);
        assert!(matches!(
            retry("nope").await.err(),
            Some(StoreError::NotFound)
        ));
        let nowhere = NewTurn {
            turn_id: "x",
            conversation_id: "nope",
            text: "a",
            device: "test",
        };
        assert!(matches!(
            store.accept_turn(&nowhere).await.err(),
            Some(StoreError::NotFound)
        ));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn messages_sent_at_once_each_get_a_place() {
    for database in Database::each() {
        let store = database.open().await;
        let id = store.create_conversation().await.unwrap().id;
        let sending: Vec<_> = (0..12)
            .map(|n| {
                let (store, id) = (Arc::clone(&store), id.clone());
                tokio::spawn(async move { accept(&*store, &id, &n.to_string()).await.position })
            })
            .collect();
        let mut positions = Vec::new();
        for task in sending {
            positions.push(task.await.unwrap());
        }
        positions.sort_unstable();
        assert_eq!(positions, (0..12).collect::<Vec<_>>());
    }
}

#[tokio::test]
async fn deleting_a_conversation_removes_everything_in_it() {
    for database in Database::each() {
        let store = database.open().await;
        let id = store.create_conversation().await.unwrap().id;
        let turn = accept(&*store, &id, "a").await;
        finish(&*store, &turn, TurnStatus::Failed, "half").await;
        store
            .accept_retry(&new_id(), &turn.id, "test")
            .await
            .unwrap();
        store.delete_conversation(&id).await.unwrap();
        assert!(store.conversations().await.unwrap().is_empty());
        assert!(store.trace(&turn.id).await.unwrap().is_empty());
        for missing in [
            store.turn(&turn.id).await.err(),
            store.conversation(&id).await.err(),
            store.delete_conversation(&id).await.err(),
        ] {
            assert!(matches!(missing, Some(StoreError::NotFound)));
        }
        // A reply still being written has nowhere to go and must not bring it back.
        assert!(
            store
                .add_step(&turn, StepDetail::FirstToken { reasoning: false })
                .await
                .is_err()
        );
    }
}

#[tokio::test]
async fn unfinished_turns_are_ended_once() {
    for database in Database::each() {
        let store = database.open().await;
        store.claim().await.unwrap();
        store.claim().await.unwrap();
        let id = store.create_conversation().await.unwrap().id;
        let turn = accept(&*store, &id, "a").await;
        store
            .set_status(&turn.id, TurnStatus::Streaming)
            .await
            .unwrap();
        store.save_partial(&turn.id, "half").await.unwrap();
        assert_eq!(fail_unfinished(&*store).await.unwrap(), 1);
        assert_eq!(fail_unfinished(&*store).await.unwrap(), 0);
        let turn = store.turn(&turn.id).await.unwrap();
        let error = turn.error.unwrap();
        assert_eq!(
            (error.kind, error.stage),
            (ErrorKind::HostStopped, Stage::Stream)
        );
        assert_eq!(turn.reply_text, "half");
        store.release().await;
    }
}

#[tokio::test]
async fn devices_are_known_by_a_hash_and_can_be_revoked() {
    for database in Database::each() {
        let store = database.open().await;
        let (device, token) = store.add_device("筆電").await.unwrap();
        assert_eq!(
            store.devices().await.unwrap(),
            std::slice::from_ref(&device)
        );
        let known = store.authenticate(&token).await.unwrap().unwrap();
        assert_eq!((known.id, known.online), (device.id.clone(), true));
        assert!(store.devices().await.unwrap()[0].last_seen_at.is_some());
        assert!(store.authenticate("loki_wrong").await.unwrap().is_none());
        assert!(store.device_is_active(&device.id).await.unwrap());

        store.revoke_device(&device.id).await.unwrap();
        assert!(store.authenticate(&token).await.unwrap().is_none());
        assert!(!store.device_is_active(&device.id).await.unwrap());
        assert!(store.devices().await.unwrap().is_empty());
        assert!(matches!(
            store.revoke_device(&device.id).await.err(),
            Some(StoreError::NotFound)
        ));
    }
}

#[tokio::test]
async fn odd_characters_never_stop_a_save() {
    for database in Database::each() {
        let store = database.open().await;
        let id = store.create_conversation().await.unwrap().id;
        let turn = accept(&*store, &id, "a\0b '; DROP TABLE turns; -- \\").await;
        store
            .add_step(
                &turn,
                StepDetail::Received {
                    device: "\0".into(),
                },
            )
            .await
            .unwrap();
        let done = finish(&*store, &turn, TurnStatus::Completed, "x\0y").await;
        assert_eq!(done.reply_text.replace('\0', ""), "xy");
        assert_eq!(store.trace(&turn.id).await.unwrap().len(), 3);
    }
}

/// SQLite is covered by the lock on the data folder.
#[tokio::test]
async fn a_postgres_database_has_one_host_at_a_time() {
    let Ok(url) = std::env::var("LOKI_TEST_DATABASE_URL") else {
        return;
    };
    let schema = format!("test_{}", new_id().replace('-', ""));
    let open = async || Postgres::connect(&url, &schema).await.unwrap();
    let (first, second) = (open().await, open().await);
    Store::claim(&first).await.unwrap();
    assert!(matches!(
        Store::claim(&second).await,
        Err(StoreError::InUse)
    ));
    // Adding a device from the command line works while a host runs.
    Store::add_device(&second, "x").await.unwrap();
    Store::release(&first).await;
    Store::claim(&second).await.unwrap();
    drop(second);
    Store::claim(&first).await.unwrap();
}

#[tokio::test]
async fn memories_keep_their_vectors_and_leave_with_their_conversation() {
    for database in Database::each() {
        let store = database.open().await;
        let conversation = store.create_conversation().await.unwrap();
        let turn = accept(&*store, &conversation.id, "帶傘").await;
        assert!(
            store.unremembered(10, false).await.unwrap().is_empty(),
            "not finished"
        );
        finish(&*store, &turn, TurnStatus::Completed, "好").await;
        assert_eq!(store.unremembered(10, false).await.unwrap()[0].id, turn.id);

        let vector = Vector {
            embedder: "e",
            values: &[0.5, -1.25],
        };
        let exchange = NewMemory {
            text: "x",
            turn_id: Some(&turn.id),
            vector: Some(vector),
        };
        let saved = store.add_memory(&exchange).await.unwrap().unwrap();
        assert_eq!(saved.place, Some((conversation.id.clone(), 0)));
        assert_eq!(saved.created_at, turn.created_at);
        assert_eq!(store.add_memory(&exchange).await.unwrap(), None, "once");
        assert!(store.unremembered(10, false).await.unwrap().is_empty());

        let fact = NewMemory {
            text: "事實",
            turn_id: None,
            vector: None,
        };
        let fact = store.add_memory(&fact).await.unwrap().unwrap();
        assert!(fact.vector.is_empty() && fact.place.is_none());
        store.set_vector(&fact.id, vector).await.unwrap();

        store.release().await;
        drop(store);
        let store = database.open().await;
        let memories = store.memories().await.unwrap();
        assert_eq!(memories.len(), 2);
        assert!(
            memories
                .iter()
                .all(|m| m.vector == [0.5, -1.25] && m.embedder == "e")
        );

        store.delete_conversation(&conversation.id).await.unwrap();
        assert_eq!(store.memories().await.unwrap().len(), 1);
        assert_eq!(
            store.add_memory(&exchange).await.unwrap(),
            None,
            "its turn is gone"
        );
        store.delete_memory(&fact.id).await.unwrap();
        assert!(matches!(
            store.delete_memory(&fact.id).await,
            Err(StoreError::NotFound)
        ));
    }
}

#[tokio::test]
async fn an_answer_found_with_a_tool_is_not_remembered() {
    for database in Database::each() {
        let store = database.open().await;
        let id = store.create_conversation().await.unwrap().id;
        let turn = accept(&*store, &id, "現在幾點？").await;
        let call = ToolRequest {
            call_id: "k".into(),
            name: "current_time".into(),
            arguments: serde_json::json!({}),
        };
        let step = StepDetail::ToolRequested {
            call,
            needs_approval: false,
            change: None,
        };
        store.add_step(&turn, step).await.unwrap();
        finish(&*store, &turn, TurnStatus::Completed, "三點").await;
        // Talking about it is not the same as doing it.
        let other = accept(&*store, &id, r#""kind":"tool_requested""#).await;
        finish(&*store, &other, TurnStatus::Completed, "好").await;
        let waiting = store.unremembered(10, false).await.unwrap();
        assert_eq!(waiting.len(), 1);
        assert_eq!(waiting[0].id, other.id);
    }
}

async fn remember(store: &dyn Store, text: &str) -> String {
    let fact = NewMemory {
        text,
        turn_id: None,
        vector: None,
    };
    store.add_memory(&fact).await.unwrap().unwrap().id
}

async fn known(store: &dyn Store) -> Vec<String> {
    let mut texts: Vec<_> = store
        .memories()
        .await
        .unwrap()
        .into_iter()
        .map(|memory| memory.text)
        .collect();
    texts.sort();
    texts
}

fn merge(text: &str, originals: &[&str]) -> NewChange {
    NewChange::Merge {
        text: text.into(),
        originals: originals.iter().map(|&id| id.to_owned()).collect(),
    }
}

#[tokio::test]
async fn a_dream_adds_what_was_said_and_each_thing_can_be_undone() {
    for database in Database::each() {
        let store = database.open().await;
        assert_eq!(store.last_dream().await.unwrap(), None);
        let conversation = store.create_conversation().await.unwrap().id;
        let turn = accept(&*store, &conversation, "我搬到台中了").await;
        finish(&*store, &turn, TurnStatus::Failed, "").await;
        let again = store
            .accept_retry(&new_id(), &turn.id, "test")
            .await
            .unwrap();
        finish(&*store, &again.turn, TurnStatus::Completed, "好").await;
        let said = store.said_since(0, 10).await.unwrap();
        assert_eq!(said.len(), 1, "said once, answered twice");
        assert_eq!(said[0].text, "我搬到台中了");

        let add = NewChange::Add {
            text: "住在台中\0".replace('\0', ""),
            turn_id: said[0].turn_id.clone(),
            quote: "搬到台中".into(),
            at: said[0].at,
        };
        let gone = NewChange::Add {
            text: "不存在".into(),
            turn_id: "gone".into(),
            quote: "x".into(),
            at: 1,
        };
        let report = store
            .save_dream(said[0].at, &[add.clone(), gone])
            .await
            .unwrap();
        let expected = DreamReport {
            added: 1,
            ..DreamReport::default()
        };
        assert_eq!(report, expected);
        let last = store.last_dream().await.unwrap().unwrap();
        assert_eq!(last.heard_until, said[0].at);
        assert!(
            store
                .said_since(last.heard_until, 10)
                .await
                .unwrap()
                .is_empty()
        );

        let changes = store.dream_changes(10).await.unwrap();
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0].kind, DreamKind::Added);
        assert_eq!(changes[0].memory.text, "住在台中");
        assert_eq!(changes[0].memory.created_at, said[0].at);
        assert_eq!(changes[0].because, "搬到台中");
        store.undo_change(&changes[0].id).await.unwrap();
        assert!(store.dream_changes(10).await.unwrap().is_empty());
        assert!(matches!(
            store.undo_change(&changes[0].id).await,
            Err(StoreError::NotFound)
        ));

        // The quote leaves with its conversation, the fact stays.
        store.save_dream(said[0].at, &[add]).await.unwrap();
        store.delete_conversation(&conversation).await.unwrap();
        assert!(store.dream_changes(10).await.unwrap().is_empty());
        assert_eq!(known(&*store).await, ["住在台中"]);
    }
}

#[tokio::test]
async fn merged_memories_wait_out_of_sight_until_the_merge_is_undone() {
    for database in Database::each() {
        let store = database.open().await;
        let a = remember(&*store, "a").await;
        let b = remember(&*store, "b").await;
        let c = remember(&*store, "c").await;
        store
            .save_dream(0, &[merge("ab", &[&a, &b])])
            .await
            .unwrap();
        assert_eq!(known(&*store).await, ["ab", "c"]);
        let first = store.dream_changes(10).await.unwrap().remove(0);
        let texts: Vec<_> = first.others.iter().map(|it| it.text.as_str()).collect();
        assert_eq!((first.kind, texts), (DreamKind::Merged, vec!["a", "b"]));

        // One of them is out of sight, so it cannot be merged once more.
        let report = store
            .save_dream(0, &[merge("ac", &[&a, &c])])
            .await
            .unwrap();
        assert_eq!(report, DreamReport::default());

        // Merged again: only the last step can be taken back.
        let second = [merge("abc", &[&first.memory.id, &c])];
        store.save_dream(0, &second).await.unwrap();
        assert_eq!(known(&*store).await, ["abc"]);
        assert!(store.undo_change(&first.id).await.is_err());
        let last = store.dream_changes(10).await.unwrap();
        assert_eq!(last.len(), 1);
        store.undo_change(&last[0].id).await.unwrap();
        assert_eq!(known(&*store).await, ["ab", "c"]);
        store.undo_change(&first.id).await.unwrap();
        assert_eq!(known(&*store).await, ["a", "b", "c"]);
        let apart = store.kept_apart().await.unwrap();
        assert!(apart.contains(&pair(&b, &a)), "not merged again tomorrow");

        // What one of them becomes later stays apart from the other.
        store
            .save_dream(0, &[merge("ac", &[&a, &c])])
            .await
            .unwrap();
        let merged = store.dream_changes(10).await.unwrap().remove(0);
        let apart = store.kept_apart().await.unwrap();
        assert!(apart.contains(&pair(&merged.memory.id, &b)));
        store.undo_change(&merged.id).await.unwrap();

        // Forgetting what they became forgets them too.
        store
            .save_dream(0, &[merge("ab", &[&a, &b])])
            .await
            .unwrap();
        let merged = store.dream_changes(10).await.unwrap().remove(0);
        store.delete_memory(&merged.memory.id).await.unwrap();
        assert_eq!(known(&*store).await, ["c"]);
    }
}

#[tokio::test]
async fn two_memories_that_disagree_are_only_pointed_out() {
    for database in Database::each() {
        let store = database.open().await;
        let a = remember(&*store, "住在台北").await;
        let b = remember(&*store, "住在台中").await;
        let conflict = |other: &str| NewChange::Conflict {
            one: a.clone(),
            other: other.into(),
            why: "兩個住處".into(),
        };
        let changes = [conflict(&b), conflict("gone")];
        let report = store.save_dream(0, &changes).await.unwrap();
        assert_eq!(report.conflicts, 1);
        assert_eq!(known(&*store).await.len(), 2);
        assert_eq!(store.kept_apart().await.unwrap(), [pair(&a, &b)]);
        let open = store.dream_changes(10).await.unwrap().remove(0);
        assert_eq!(open.memory.id, a);
        assert_eq!(open.others[0].id, b);

        // The last one saved counts, even within the same moment.
        store.save_dream(i64::MAX, &[]).await.unwrap();
        store.save_dream(7, &[]).await.unwrap();
        assert_eq!(store.last_dream().await.unwrap().unwrap().heard_until, 7);

        // Both may stand, and it is not brought up again.
        store.undo_change(&open.id).await.unwrap();
        assert!(store.dream_changes(10).await.unwrap().is_empty());
        assert_eq!(store.kept_apart().await.unwrap(), [pair(&a, &b)]);

        // Or one of them goes, which settles it.
        store.save_dream(0, &[conflict(&b)]).await.unwrap();
        store.delete_memory(&a).await.unwrap();
        assert!(store.dream_changes(10).await.unwrap().is_empty());
        assert_eq!(known(&*store).await, ["住在台中"]);
    }
}
