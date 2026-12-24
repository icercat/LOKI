use loki_core::store::NewTurn;
use loki_stores::Sqlite;

use super::*;

struct Kit {
    data: tempfile::TempDir,
    inbox: Inbox,
    store: Sqlite,
    conversation: String,
}

async fn kit() -> Kit {
    let data = tempfile::tempdir().unwrap();
    let store = Sqlite::in_memory().unwrap();
    let conversation = store.create_conversation().await.unwrap().id;
    // An empty one would be given out again.
    let new = NewTurn {
        turn_id: "t",
        conversation_id: &conversation,
        text: "hi",
        device: "test",
    };
    store.accept_turn(&new).await.unwrap();
    Kit {
        inbox: Inbox::new(data.path()).unwrap(),
        data,
        store,
        conversation,
    }
}

impl Kit {
    async fn add(&self, name: &str, data: &[u8], path: Option<&str>) -> Result<String, String> {
        self.add_to(&self.conversation, name, data, path).await
    }

    async fn add_to(
        &self,
        conversation: &str,
        name: &str,
        data: &[u8],
        path: Option<&str>,
    ) -> Result<String, String> {
        let part = Part {
            conversation_id: conversation.into(),
            name: name.into(),
            data: STANDARD.encode(data),
            path: path.map(str::to_owned),
        };
        match self.inbox.add(&self.store, part).await {
            ServerMessage::FileAdded { path } => Ok(path),
            ServerMessage::Error { code, .. } => Err(code),
            other => panic!("{other:?}"),
        }
    }

    async fn delete(&self) {
        let delete = async { Ok(self.store.delete_conversation(&self.conversation).await?) };
        let deleting = self.inbox.delete_with(&self.conversation, delete);
        deleting.await.unwrap();
    }
}

fn name_of(path: &str) -> &str {
    Path::new(path).file_name().unwrap().to_str().unwrap()
}

#[tokio::test]
async fn a_file_arrives_in_parts_and_keeps_its_name() {
    let kit = kit().await;
    let path = kit.add("年度報告.pdf", b"one ", None).await.unwrap();
    assert!(Path::new(&path).is_absolute());
    let again = kit.add("年度報告.pdf", b"two", Some(&path)).await.unwrap();
    assert_eq!(path, again);
    assert_eq!(fs::read(&path).unwrap(), b"one two");

    let second = kit.add("年度報告.pdf", b"other", None).await.unwrap();
    assert_eq!(name_of(&second), "年度報告 (2).pdf");
    assert_eq!(fs::read(&path).unwrap(), b"one two");
}

#[test]
fn names_are_made_fit_for_windows() {
    for (given, expected) in [
        ("a.txt", "a.txt"),
        ("../../etc/passwd", "passwd"),
        ("C:\\Users\\me\\a.txt", "a.txt"),
        ("a.txt:hidden", "a.txt_hidden"),
        ("CON", "_CON"),
        ("nul.txt", "_nul.txt"),
        ("com1.tar.gz", "_com1.tar.gz"),
        ("console.txt", "console.txt"),
        (" .. ", "file"),
        ("", "file"),
        (".env", "env"),
        ("a. . .", "a"),
        ("what?.txt", "what_.txt"),
        ("cod\u{202e}fdp.exe\n", "codfdp.exe"),
    ] {
        let (stem, ending) = clean(given);
        assert_eq!(stem + &ending, expected, "{given}");
    }
    let (stem, ending) = clean(&format!("{}.docx", "長".repeat(300)));
    assert!(stem.len() <= MAX_NAME_BYTES && ending == ".docx");
}

#[tokio::test]
async fn a_part_goes_only_to_a_file_of_the_same_conversation() {
    let kit = kit().await;
    let path = kit.add("a.txt", b"a", None).await.unwrap();
    let outside = kit.data.path().join("config.toml");
    fs::write(&outside, "mine").unwrap();
    let other = kit.store.create_conversation().await.unwrap().id;
    let elsewhere = kit.add_to(&other, "b.txt", b"b", None).await.unwrap();

    let folder = Path::new(&path).parent().unwrap().display().to_string();
    let mut foreign = vec![
        outside.display().to_string(),
        elsewhere.clone(),
        folder.clone(),
        format!("{folder}/../../config.toml"),
        format!("{folder}/missing.txt"),
        format!("{folder}/a.txt:stream"),
        "a.txt".into(),
        String::new(),
    ];
    #[cfg(unix)]
    {
        let link = format!("{folder}/link");
        std::os::unix::fs::symlink(&outside, &link).unwrap();
        foreign.push(link);
    }
    for path in &mut foreign {
        let answer = kit.add("a.txt", b"x", Some(path)).await;
        assert_eq!(answer, Err("bad_message".into()), "{path}");
    }
    assert_eq!(fs::read(&outside).unwrap(), b"mine");
    assert_eq!(fs::read(&elsewhere).unwrap(), b"b");
}

#[tokio::test]
async fn there_are_limits() {
    let kit = kit().await;
    let part = vec![0; MAX_PART_BYTES];
    let larger = vec![0; MAX_PART_BYTES + 3];
    let answer = kit.add("a", &larger, None).await;
    assert_eq!(answer, Err("too_large".into()));

    let path = kit.add("a", &part, None).await.unwrap();
    for _ in 1..20 {
        kit.add("a", &part, Some(&path)).await.unwrap();
    }
    let answer = kit.add("a", b"x", Some(&path)).await;
    assert_eq!(answer, Err("too_large".into()));
    assert!(!Path::new(&path).exists(), "half a file is of no use");

    for _ in 0..MAX_FILES {
        kit.add("a.txt", b"", None).await.unwrap();
    }
    let answer = kit.add("a.txt", b"", None).await;
    assert_eq!(answer, Err("too_many".into()));
}

#[tokio::test]
async fn an_unknown_conversation_gets_no_files() {
    let kit = kit().await;
    for id in ["nobody", "", "..", "../x", "a/b"] {
        let answer = kit.add_to(id, "a.txt", b"x", None).await;
        assert_eq!(answer, Err("not_found".into()), "{id}");
    }
    assert!(!kit.inbox.folder().exists());
}

#[tokio::test]
async fn files_go_with_their_conversation() {
    let kit = kit().await;
    let path = kit.add("a.txt", b"x", None).await.unwrap();
    kit.delete().await;
    assert!(!Path::new(&path).exists());
    assert_eq!(fs::read_dir(kit.inbox.folder()).unwrap().count(), 0);
    let late = kit.add("a.txt", b"x", None).await;
    assert_eq!(late, Err("not_found".into()));
}

#[tokio::test]
async fn what_could_not_be_deleted_goes_at_the_next_start() {
    let kit = kit().await;
    let gone = kit.add("a.txt", b"x", None).await.unwrap();
    let kept = kit.store.create_conversation().await.unwrap().id;
    let kept_file = kit.add_to(&kept, "b.txt", b"x", None).await.unwrap();
    fs::write(kit.inbox.mark_of(&kit.conversation), "").unwrap();
    fs::write(kit.inbox.mark_of(&kept), "").unwrap();
    let deleted = kit.store.delete_conversation(&kit.conversation);
    deleted.await.unwrap();

    kit.inbox.tidy(&kit.store).await;
    assert!(!Path::new(&gone).exists() && Path::new(&kept_file).exists());
    assert_eq!(fs::read_dir(kit.inbox.folder()).unwrap().count(), 1);
}

#[tokio::test]
async fn all_conversations_together_have_a_limit() {
    let mut kit = kit().await;
    kit.inbox.most_bytes = 10;
    let path = kit.add("a.txt", b"12345", None).await.unwrap();
    let other = kit.store.create_conversation().await.unwrap().id;
    assert!(kit.add_to(&other, "b.txt", b"12345", None).await.is_ok());
    for path in [None, Some(path.as_str())] {
        let answer = kit.add("a.txt", b"6", path).await;
        assert_eq!(answer, Err("inbox_full".into()));
    }
    // What is there already is still whole.
    assert_eq!(fs::read(&path).unwrap(), b"12345");
}
