use loki_core::{
    Store,
    store::{NewMemory, NewTurn, Outcome, Vector, fail_unfinished},
};
use loki_protocol::{StepDetail, TurnStatus};
use loki_stores::Sqlite;
use tempfile::tempdir;

async fn queue(store: &Sqlite, thread: &str, id: &str) {
    assert!(
        store
            .accept_turn(&NewTurn {
                turn_id: id,
                conversation_id: thread,
                device: "test",
                text: id,
            })
            .await
            .unwrap()
            .is_new
    );
}

async fn finish(store: &Sqlite, id: &str, reply: &str) {
    store
        .finish_turn(
            id,
            &Outcome {
                status: TurnStatus::Completed,
                reply,
                error: None,
                usage: None,
            },
            StepDetail::Completed {
                finish: "stop".into(),
                usage: None,
                reply: reply.into(),
                reasoning: String::new(),
            },
        )
        .await
        .unwrap();
}

#[tokio::test]
async fn two_live_hosts_keep_independent_queues_and_publish_complete_turns() {
    let root = tempdir().unwrap();
    let canonical = root.path().join("stable.db");
    let local = root.path().join("preview.db");
    let stable = Sqlite::open(&canonical).unwrap();
    let preview = Sqlite::shared(&canonical, &local).unwrap();
    let thread = stable.create_conversation().await.unwrap().id;
    queue(&preview, &thread, "preview").await;
    queue(&preview, &thread, "next").await;
    preview
        .set_status("preview", TurnStatus::Streaming)
        .await
        .unwrap();
    preview
        .save_partial("preview", "still working")
        .await
        .unwrap();
    assert!(stable.turns(&thread).await.unwrap().is_empty());
    assert_eq!(
        fail_unfinished(&Sqlite::open(&canonical).unwrap())
            .await
            .unwrap(),
        0
    );
    queue(&stable, &thread, "stable").await;
    assert_eq!(
        preview.next_queued(&thread).await.unwrap().unwrap().id,
        "next"
    );
    assert_eq!(
        stable.next_queued(&thread).await.unwrap().unwrap().id,
        "stable"
    );
    finish(&stable, "stable", "stable reply").await;
    finish(&preview, "preview", "preview reply").await;
    finish(&preview, "next", "next reply").await;
    let turns = stable.turns(&thread).await.unwrap();
    assert_eq!(turns.len(), 3);
    assert_eq!(turns[1].user_text, "preview");
    assert_eq!(turns[1].reply_text, "preview reply");
    assert_eq!(turns, preview.turns(&thread).await.unwrap());
    assert_eq!(stable.trace("preview").await.unwrap().len(), 2);
    let remark = preview
        .append_remark("remark-id", "test", "hi")
        .await
        .unwrap();
    assert_eq!(
        stable.turns(&remark.turn.conversation_id).await.unwrap()[0].reply_text,
        "hi"
    );
    queue(&stable, &thread, "unrelated").await;
    assert!(preview.delete_conversation(&thread).await.is_err());
    queue(&preview, &thread, "mine").await;
    drop(preview);
    let reopened = Sqlite::shared(&canonical, &local).unwrap();
    assert_eq!(fail_unfinished(&reopened).await.unwrap(), 1);
    assert_eq!(
        stable.turn("unrelated").await.unwrap().status,
        TurnStatus::Queued
    );
    assert_eq!(
        stable.turn("mine").await.unwrap().status,
        TurnStatus::Failed
    );
}

#[tokio::test]
async fn preview_retries_keep_the_original_message_and_deletions_are_visible() {
    let root = tempdir().unwrap();
    let canonical = root.path().join("stable.db");
    let local = root.path().join("preview.db");
    let stable = Sqlite::open(&canonical).unwrap();
    let preview = Sqlite::shared(&canonical, &local).unwrap();
    let id = preview.create_conversation().await.unwrap().id;
    queue(&stable, &id, "first").await;
    fail_unfinished(&stable).await.unwrap();
    let retry = preview
        .accept_retry("second", "first", "test")
        .await
        .unwrap();
    assert_eq!(retry.turn.user_text, "first");
    finish(&preview, "second", "done").await;
    let turns = stable.turns(&id).await.unwrap();
    assert_eq!(turns[1].attempt, 2);
    assert_eq!(turns[1].position, turns[0].position);
    assert_eq!(turns[1].reply_text, "done");
    stable.delete_conversation(&id).await.unwrap();
    assert!(preview.conversation(&id).await.is_err());
    assert!(preview.trace("second").await.unwrap().is_empty());
    assert!(Sqlite::shared(&canonical, &canonical).is_err());
}

#[tokio::test]
async fn facts_and_knowledge_are_shared_but_device_tokens_and_indexes_are_not() {
    let root = tempdir().unwrap();
    let canonical = root.path().join("stable.db");
    let local = root.path().join("preview.db");
    let stable = Sqlite::open(&canonical).unwrap();
    let preview = Sqlite::shared(&canonical, &local).unwrap();
    let (_, s) = stable.add_device("stable").await.unwrap();
    let (_, p) = preview.add_device("lab").await.unwrap();
    assert!(preview.authenticate(&s).await.unwrap().is_none());
    assert!(stable.authenticate(&p).await.unwrap().is_none());
    assert!(preview.authenticate(&p).await.unwrap().is_some());
    let v = Vector {
        embedder: "stable",
        values: &[1.0, 0.0],
    };
    let q = Vector {
        embedder: "qwen",
        values: &[0.0, 1.0, 0.0],
    };
    let saved = stable
        .add_memory(&NewMemory {
            text: "fact",
            turn_id: None,
            vector: Some(v),
        })
        .await
        .unwrap()
        .unwrap();
    assert_eq!(preview.memories().await.unwrap()[0].text, "fact");
    preview.set_vector(&saved.id, q).await.unwrap();
    assert_eq!(stable.memories().await.unwrap()[0].vector, v.values);
    assert_eq!(preview.memories().await.unwrap()[0].vector, q.values);
    let second = preview
        .add_memory(&NewMemory {
            text: "second",
            turn_id: None,
            vector: Some(q),
        })
        .await
        .unwrap()
        .unwrap();
    assert!(
        stable
            .memories()
            .await
            .unwrap()
            .iter()
            .any(|m| m.text == "second" && m.vector.is_empty())
    );
    assert!(
        stable
            .move_to_knowledge(&second.id, "source")
            .await
            .unwrap()
    );
    assert_eq!(preview.knowledge().await.unwrap()[0].text, "second");
    preview
        .add_knowledge("preview", &["third".to_owned()])
        .await
        .unwrap();
    assert_eq!(stable.knowledge().await.unwrap().len(), 2);
    preview.delete_memory(&saved.id).await.unwrap();
    assert!(stable.memories().await.unwrap().is_empty());
}
