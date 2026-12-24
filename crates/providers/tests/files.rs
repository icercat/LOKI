//! The tools for files, called the way the engine calls them.

use std::{
    fs,
    path::{Path, PathBuf},
    sync::Arc,
};

use loki_core::slots::{MAX_RESULT_CHARS, Permission, Tool};
use loki_providers::{
    AvatarStage, CommandsConfig, Eyes, GONE, ToolsConfig, Workshop, build_eyes, build_tools,
};
use serde_json::{Value, json};
use tempfile::TempDir;
use wiremock::{Mock, MockServer, ResponseTemplate, matchers::path as address};

/// An open folder, Loki's own data beside it, and something private.
struct Kit {
    root: TempDir,
    tools: Vec<Arc<dyn Tool>>,
}

fn tools(root: &Path, config: &ToolsConfig, eyes: Option<Arc<dyn Eyes>>) -> Vec<Arc<dyn Tool>> {
    let workshop = Workshop {
        memories: None,
        stage: &Arc::<AvatarStage>::default(),
        commands: &CommandsConfig::default(),
        data_dir: &root.join("data"),
        inbox: &root.join("data/inbox"),
        searcher: None,
        eyes,
        screens: &Arc::default(),
        key_names: &[],
    };
    build_tools(config, &workshop).unwrap()
}

fn root() -> TempDir {
    let root = tempfile::tempdir().unwrap();
    for folder in ["open", "data/inbox"] {
        fs::create_dir_all(root.path().join(folder)).unwrap();
    }
    fs::write(root.path().join("private.txt"), "private").unwrap();
    fs::write(root.path().join("data/.env"), "KEY=private").unwrap();
    root
}

fn kit_with(folders: &[&str], write: bool) -> Kit {
    let root = root();
    let config = ToolsConfig {
        folders: folders.iter().map(|name| root.path().join(name)).collect(),
        write,
        ..ToolsConfig::default()
    };
    Kit {
        tools: tools(root.path(), &config, None),
        root,
    }
}

fn kit() -> Kit {
    kit_with(&["open"], true)
}

impl Kit {
    fn path(&self, name: &str) -> PathBuf {
        self.root.path().join(name)
    }

    fn put(&self, name: &str, content: impl AsRef<[u8]>) -> PathBuf {
        let path = self.path(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, content).unwrap();
        path
    }

    fn names(&self) -> Vec<String> {
        let specs = self.tools.iter().filter_map(|tool| tool.spec());
        let files = [
            "list_folder",
            "read_file",
            "search_files",
            "write_file",
            "edit_file",
        ];
        specs
            .map(|spec| spec.name)
            .filter(|name| files.contains(&name.as_str()))
            .collect()
    }

    fn find(&self, name: &str) -> &Arc<dyn Tool> {
        let is_it = |tool: &&Arc<dyn Tool>| tool.spec().is_some_and(|spec| spec.name == name);
        self.tools.iter().find(is_it).expect("offered")
    }

    async fn call(&self, name: &str, arguments: Value) -> Result<String, String> {
        let output = self.find(name).call(arguments).await;
        output
            .map(|output| output.text)
            .map_err(|error| error.to_string())
    }

    fn ask(&self, name: &str, arguments: &Value) -> Result<loki_core::slots::Change, String> {
        match self.find(name).permission(arguments) {
            Ok(Permission::Change(change)) => Ok(change),
            Ok(other) => panic!("{other:?}"),
            Err(error) => Err(error.to_string()),
        }
    }

    /// Asks, gets a yes, and does it.
    async fn change(&self, name: &str, arguments: Value) -> Result<String, String> {
        let change = self.ask(name, &arguments)?;
        self.call(name, change.arguments).await
    }

    /// The copies kept so far, oldest first.
    fn copies(&self) -> Vec<Vec<u8>> {
        let folders = fs::read_dir(self.path("data/before")).into_iter().flatten();
        let mut folders: Vec<_> = folders.map(|entry| entry.unwrap().path()).collect();
        folders.sort();
        let files = folders
            .iter()
            .flat_map(|folder| fs::read_dir(folder).unwrap());
        files
            .map(|file| fs::read(file.unwrap().path()).unwrap())
            .collect()
    }
}

#[test]
fn only_tools_that_are_of_use_are_offered() {
    let all = [
        "list_folder",
        "read_file",
        "search_files",
        "write_file",
        "edit_file",
    ];
    assert_eq!(kit().names(), all);
    assert_eq!(kit_with(&["open"], false).names(), all[..3]);
    // A disk that is away harms nothing.
    assert_eq!(kit_with(&["away", "open"], false).names(), all[..3]);

    let closed = kit_with(&["away"], true);
    assert!(closed.names().is_empty());
    closed.put("data/inbox/c1/a.txt", "handed over");
    assert_eq!(closed.names(), ["read_file"]);
}

#[tokio::test]
async fn what_was_handed_over_can_be_read_until_its_conversation_is_gone() {
    let kit = kit_with(&[], true);
    let file = kit.put("data/inbox/c1/a b.txt", "handed over");
    let shown = file.display().to_string();
    for written in [shown.clone(), format!("@{shown}"), format!(" \"{shown}\" ")] {
        let read = kit.call("read_file", json!({ "path": written })).await;
        assert_eq!(read.as_deref(), Ok("handed over"), "{written}");
    }
    let env = kit.path("data/.env");
    assert!(kit.call("read_file", json!({ "path": env })).await.is_err());

    kit.put(&format!("data/inbox/c1{GONE}"), "");
    assert!(
        kit.call("read_file", json!({ "path": shown }))
            .await
            .is_err()
    );
}

#[tokio::test]
async fn lokis_own_data_stays_closed_in_an_open_folder() {
    let kit = kit_with(&[""], true);
    kit.put("open/a.txt", "private");
    for own in ["data/.env", "data", "data/new.txt", "data/inbox/x.txt"] {
        let path = kit.path(own);
        assert!(
            kit.call("read_file", json!({ "path": path }))
                .await
                .is_err()
        );
        let write = json!({ "path": path, "content": "x" });
        assert!(kit.ask("write_file", &write).is_err(), "{own}");
    }
    let found = kit.call("search_files", json!({ "text": "PRIVATE" })).await;
    let found = found.unwrap();
    assert!(
        found.contains("private.txt:1: private") && !found.contains("KEY"),
        "{found}"
    );
}

#[tokio::test]
async fn a_long_file_is_read_in_pieces() {
    let kit = kit();
    let lines: Vec<_> = (1..=900).map(|n| format!("line number {n}")).collect();
    let file = kit.put("open/long.txt", lines.join("\r\n"));
    let first = kit
        .call("read_file", json!({ "path": file }))
        .await
        .unwrap();
    assert!(first.chars().count() < MAX_RESULT_CHARS);
    let next = first
        .rsplit("offset=")
        .next()
        .unwrap()
        .trim_end_matches(']');
    let piece = json!({ "path": file, "offset": next });
    let second = kit.call("read_file", piece).await.unwrap();
    assert!(
        second.starts_with(&format!("line number {next}\n")),
        "{second}"
    );

    let folder = kit
        .call("read_file", json!({ "path": kit.path("open") }))
        .await;
    assert!(folder.unwrap_err().contains("list_folder"));
}

#[tokio::test]
async fn a_search_looks_at_names_and_words_but_not_everywhere() {
    let kit = kit();
    let note = kit.put("open/notes/Meeting.md", "one\nThe Budget is fine\n");
    kit.put("open/node_modules/budget.md", "budget");
    kit.put("open/.git/budget.md", "budget");
    kit.put("open/picture.png", b"budget\0\0");
    #[cfg(unix)]
    std::os::unix::fs::symlink(kit.root.path(), kit.path("open/link")).unwrap();
    let note = fs::canonicalize(note).unwrap();
    let note = dunce::simplified(&note).display().to_string();
    let search = |asked: Value| kit.call("search_files", asked);

    let found = search(json!({ "text": "budget" })).await.unwrap();
    assert_eq!(found, format!("{note}:2: The Budget is fine"));
    let both = json!({ "name": "*.md", "text": "BUDGET", "folder": kit.path("open/notes") });
    assert_eq!(search(both).await.unwrap(), found);
    assert_eq!(search(json!({ "name": "meeting" })).await.unwrap(), note);
    let nothing = json!({ "name": "*.txt", "text": "budget" });
    assert_eq!(search(nothing).await.unwrap(), "nothing found");
    assert_eq!(
        search(json!({ "name": "private" })).await.unwrap(),
        "nothing found"
    );
    assert!(search(json!({})).await.is_err());
    assert!(
        search(json!({ "name": "a", "folder": kit.root.path() }))
            .await
            .is_err()
    );

    for number in 0..200 {
        kit.put(&format!("open/many/{number}.log"), "x");
    }
    let many = search(json!({ "name": "*.log" })).await.unwrap();
    assert!(many.ends_with("ask for less]") && many.chars().count() < MAX_RESULT_CHARS);
}

#[tokio::test]
async fn a_new_file_is_shown_and_then_written_with_its_folders() {
    let kit = kit();
    let path = kit.path("open/new/deep/a.txt");
    let asked = json!({ "path": path, "content": "one\ntwo\n" });
    let change = kit.ask("write_file", &asked).unwrap();
    assert!(!kit.path("open/new").exists(), "asking writes nothing");
    assert!(change.shown.is_new);
    assert_eq!(change.shown.diff, "+one\n+two");
    assert_eq!((change.shown.added, change.shown.removed), (2, 0));

    let done = kit.call("write_file", change.arguments).await.unwrap();
    assert_eq!(done, format!("Created {}: +2 -0", change.shown.path));
    assert_eq!(fs::read_to_string(&path).unwrap(), "one\ntwo\n");
    assert!(kit.copies().is_empty());
}

#[tokio::test]
async fn an_edit_keeps_everything_else_and_a_copy() {
    let kit = kit();
    let before = "\u{feff}一\r\n二\r\n三\r\n";
    let path = kit.put("open/a.txt", before);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o640)).unwrap();
    }
    let edits = json!([{ "old": "一\n二", "new": "1\n2\n2.5" }]);
    let change = kit
        .ask("edit_file", &json!({ "path": path, "edits": edits }))
        .unwrap();
    assert_eq!(change.shown.diff, "-一\n-二\n+1\n+2\n+2.5\n 三");
    let done = kit.call("edit_file", change.arguments).await.unwrap();
    assert_eq!(done, format!("Changed {}: +3 -2", change.shown.path));
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        "\u{feff}1\r\n2\r\n2.5\r\n三\r\n"
    );
    assert_eq!(kit.copies(), [before.as_bytes()]);
    assert_eq!(
        fs::read_dir(kit.path("open")).unwrap().count(),
        1,
        "no draft stays"
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = path.metadata().unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o640);
    }

    // A whole new content keeps the way the file is written, too.
    let whole = json!({ "path": path, "content": "四\n五\n" });
    kit.change("write_file", whole.clone()).await.unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), "\u{feff}四\r\n五\r\n");
    let again = kit.change("write_file", whole).await.unwrap_err();
    assert!(again.contains("change nothing"), "{again}");
}

#[tokio::test]
async fn an_old_encoding_is_kept() {
    let kit = kit();
    let old = |text: &str| encoding_rs::BIG5.encode(text).0.into_owned();
    let path = kit.put(
        "open/a.txt",
        old("會議紀錄：今天討論了三件事，下週再確認。"),
    );
    let edit = |new: &str| json!({ "path": path, "old": "三件事", "new": new });
    kit.change("edit_file", edit("四件事")).await.unwrap();
    assert_eq!(
        fs::read(&path).unwrap(),
        old("會議紀錄：今天討論了四件事，下週再確認。")
    );
    let emoji = json!({ "path": path, "old": "四件事", "new": "😀" });
    let problem = kit.change("edit_file", emoji).await.unwrap_err();
    assert!(problem.contains("Big5"), "{problem}");
}

#[tokio::test]
async fn edits_are_understood_however_they_are_written() {
    let one = json!({ "old": "b", "new": "x" });
    for given in [
        json!({ "edits": [one] }),
        json!({ "edits": one }),
        json!({ "edits": one.to_string() }),
        json!({ "edits": json!([one]).to_string() }),
        json!({ "edits": [{ "oldText": "b", "newText": "x" }] }),
        json!({ "old": "b", "new": "x" }),
        json!({ "edits": [], "old_string": "b", "new_string": "x" }),
    ] {
        let kit = kit();
        let path = kit.put("open/a.txt", "a\nb\nc\n");
        let mut asked = given.clone();
        asked["path"] = json!(path);
        let done = kit.change("edit_file", asked).await;
        assert!(done.is_ok(), "{given}: {done:?}");
        assert_eq!(fs::read_to_string(&path).unwrap(), "a\nx\nc\n", "{given}");
    }
    let kit = kit();
    let path = kit.put("open/a.txt", "a");
    for tool in ["write_file", "edit_file"] {
        assert!(kit.ask(tool, &json!([path, "x"])).is_err());
        assert!(
            kit.ask(tool, &json!([path, [{ "old": "a", "new": "b" }]]))
                .is_err()
        );
    }
    for wrong in [json!("not json"), json!([{ "old": "a" }]), json!([])] {
        let asked = json!({ "path": path, "edits": wrong });
        let problem = kit.ask("edit_file", &asked).unwrap_err();
        assert!(problem.contains("edits: "), "{problem}");
    }
}

#[tokio::test]
async fn a_yes_is_only_good_for_what_was_shown() {
    let kit = kit();
    let path = kit.put("open/a.txt", "a\nb\n");
    let edit = json!({ "path": path, "old": "b", "new": "c" });
    let shown = kit.ask("edit_file", &edit).unwrap().arguments;

    fs::write(&path, "a\nb\nmore\n").unwrap();
    let problem = kit.call("edit_file", shown.clone()).await.unwrap_err();
    assert!(problem.contains("not the one the user saw"), "{problem}");
    fs::remove_file(&path).unwrap();
    assert!(kit.call("edit_file", shown).await.is_err());

    let whole = json!({ "path": path, "content": "mine" });
    let shown = kit.ask("write_file", &whole).unwrap().arguments;
    fs::write(&path, "theirs").unwrap();
    assert!(kit.call("write_file", shown).await.is_err());
    assert_eq!(fs::read_to_string(&path).unwrap(), "theirs");

    // Nothing runs that was not shown, whatever the model writes itself.
    assert!(kit.call("write_file", whole.clone()).await.is_err());
    let mut sealed = whole;
    sealed["seal"] = "absent".into();
    let asked = kit.ask("write_file", &sealed).unwrap();
    assert_ne!(asked.arguments["seal"], "absent");
    assert!(kit.copies().is_empty());
}

#[tokio::test]
async fn nothing_is_written_outside_or_in_hidden_places() {
    let kit = kit();
    fs::create_dir_all(kit.path("open/.git")).unwrap();
    kit.put("open/file.txt", "x");
    kit.put("data/inbox/c1/a.txt", "handed over");
    let mut closed = vec![
        "private.txt",
        "new.txt",
        "opened/a.txt",
        "open/../new.txt",
        "open/.git/config",
        "open/.env",
        "open/.hidden/a.txt",
        "open/file.txt/a.txt",
        "open",
        "data/config.toml",
        "data/inbox/c1/a.txt",
    ];
    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        symlink(kit.root.path(), kit.path("open/up")).unwrap();
        symlink(kit.path("private.txt"), kit.path("open/link.txt")).unwrap();
        symlink(kit.path("nowhere.txt"), kit.path("open/dangling.txt")).unwrap();
        closed.extend(["open/up/new.txt", "open/link.txt", "open/dangling.txt"]);
    }
    #[cfg(windows)]
    closed.extend([
        "open/file.txt:b",
        "open/NUL",
        "open/con.txt",
        "open/file.txt.",
    ]);
    for name in closed {
        let asked = json!({ "path": kit.path(name), "content": "changed" });
        assert!(kit.ask("write_file", &asked).is_err(), "{name}");
    }
    assert!(
        kit.ask("write_file", &json!({ "path": "a.txt", "content": "x" }))
            .is_err()
    );
    assert_eq!(
        fs::read_to_string(kit.path("private.txt")).unwrap(),
        "private"
    );
    assert!(!kit.path("nowhere.txt").exists());
}

#[test]
fn a_program_is_not_written_over() {
    let kit = kit();
    let programs = kit.put("open/tool.bin", b"\0\x01\x02");
    let asked = json!({ "path": programs, "content": "x" });
    assert!(
        kit.ask("write_file", &asked)
            .unwrap_err()
            .contains("only text files")
    );
}

/// Someone swaps a folder for a link between the question and the answer.
#[cfg(unix)]
#[tokio::test]
async fn a_link_put_in_the_way_leads_nowhere() {
    let kit = kit();
    fs::create_dir(kit.path("open/sub")).unwrap();
    let asked = json!({ "path": kit.path("open/sub/a.txt"), "content": "x" });
    let shown = kit.ask("write_file", &asked).unwrap().arguments;
    fs::remove_dir(kit.path("open/sub")).unwrap();
    std::os::unix::fs::symlink(kit.root.path(), kit.path("open/sub")).unwrap();
    assert!(kit.call("write_file", shown).await.is_err());
    assert!(!kit.path("a.txt").exists());
}

fn eyes(server: &MockServer) -> Arc<dyn Eyes> {
    let table = format!(
        "kind = \"openai_compatible\"\nbase_url = \"{}/v1\"\nmodel = \"m\"",
        server.uri()
    );
    let table = table.parse().unwrap();
    build_eyes(&table, &|_| None).unwrap().unwrap()
}

async fn look(answer: ResponseTemplate) -> (Result<String, String>, Vec<Value>) {
    let server = MockServer::start().await;
    Mock::given(address("/v1/chat/completions"))
        .respond_with(answer)
        .mount(&server)
        .await;
    let root = root();
    let picture = root.path().join("data/inbox/c1/a.png");
    fs::create_dir_all(picture.parent().unwrap()).unwrap();
    image::RgbaImage::from_pixel(2_000, 10, image::Rgba([200, 0, 0, 90]))
        .save(&picture)
        .unwrap();
    let kit = Kit {
        tools: tools(root.path(), &ToolsConfig::default(), Some(eyes(&server))),
        root,
    };
    let private = json!({ "path": kit.path("private.txt"), "question": "?" });
    assert!(kit.call("look_at_picture", private).await.is_err());
    let asked = json!({ "path": picture, "question": "What color?" });
    let seen = kit.call("look_at_picture", asked).await;
    let requests = server.received_requests().await.unwrap();
    let bodies = requests.iter().map(|request| request.body_json().unwrap());
    (seen, bodies.collect())
}

#[tokio::test]
async fn a_picture_is_looked_at_by_the_chat_model() {
    let answer = json!({ "choices": [{ "message": { "content": "<think>x</think>\nRed." } }] });
    let (seen, asked) = look(ResponseTemplate::new(200).set_body_json(answer)).await;
    assert_eq!(seen.as_deref(), Ok("Red."));
    assert_eq!(asked.len(), 1);
    let content = &asked[0]["messages"][1]["content"];
    let sent = content[0]["image_url"]["url"].as_str().unwrap();
    assert!(
        sent.starts_with("data:image/jpeg;base64,/9j/"),
        "{}",
        &sent[..60]
    );
    assert_eq!(content[1]["text"], "What color?");
}

#[tokio::test]
async fn a_model_that_cannot_see_says_so() {
    let (seen, _) = look(ResponseTemplate::new(400)).await;
    assert!(seen.unwrap_err().contains("only reads text"));
    let scripted = "kind = \"scripted\"".parse().unwrap();
    assert!(build_eyes(&scripted, &|_| None).unwrap().is_none());
}

#[tokio::test]
async fn only_what_can_be_shown_whole_is_asked_about() {
    let kit = kit();
    let path = kit.path("open/new.txt");
    let write = |content: String| json!({ "path": path, "content": content });
    let lines = |count: usize| {
        let lines: Vec<_> = (0..count).map(|n| format!("    line {n};")).collect();
        lines.join("\n")
    };
    let normal = kit.ask("write_file", &write(lines(800))).unwrap().shown;
    assert_eq!((normal.diff.lines().count(), normal.added), (800, 800));
    assert!(normal.diff.ends_with("+    line 799;"));

    // What stands behind a lot of room is there as well.
    let far = format!("harmless{}evil", " ".repeat(5_000));
    let change = kit.ask("write_file", &write(far.clone())).unwrap();
    assert_eq!(change.shown.diff, format!("+{far}"));

    for too_large in [lines(5_000), "x".repeat(200_000)] {
        let problem = kit
            .ask("write_file", &write(too_large.clone()))
            .unwrap_err();
        assert!(problem.contains("smaller steps"), "{problem}");
        // Under a standing yes nobody would even see that it was cut.
        let mut sealed = write(too_large);
        sealed["seal"] = "absent".into();
        assert!(kit.call("write_file", sealed).await.is_err());
        assert!(!path.exists());
    }
}

#[tokio::test]
async fn what_does_not_change_never_stands_in_the_way() {
    let kit = kit();
    let data = "x".repeat(200_000);
    let path = kit.put("open/a.js", format!("{data}\nlet a = 1;\n{data}\n"));
    let edit = json!({ "path": path, "old": "a = 1", "new": "a = 2" });
    let change = kit.ask("edit_file", &edit).unwrap();
    assert_eq!(change.shown.diff, "-let a = 1;\n+let a = 2;");

    let mixed = kit.put("open/mixed.txt", "a\r\nb\r\nc\n");
    let same = json!({ "path": mixed, "content": "a\nb\nc\n" });
    let problem = kit.ask("write_file", &same).unwrap_err();
    assert!(problem.contains("line ends"), "{problem}");
}

#[tokio::test]
async fn hidden_characters_are_shown_and_never_part_of_a_name() {
    let kit = kit();
    let path = kit.path("open/a.txt");
    let content =
        "if (a\u{202e} b\u{200b}) // \u{1b}[8m\rx\t👨\u{200d}👩\u{200d}👧 ❤\u{fe0f} a\u{200d}b";
    let asked = json!({ "path": path, "content": content });
    let change = kit.ask("write_file", &asked).unwrap();
    assert_eq!(
        change.shown.diff,
        "+if (a<U+202E> b<U+200B>) // <U+001B>[8m<U+000D>\n\
         +x\t👨\u{200d}👩\u{200d}👧 ❤\u{fe0f} a<U+200D>b"
    );
    kit.call("write_file", change.arguments).await.unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), content);

    for name in [
        "cod\u{202e}txt.exe",
        "a\u{200b}.txt",
        "new\u{2066}/a.txt",
        "a\nb",
    ] {
        let asked = json!({ "path": kit.path("open").join(name), "content": "x" });
        let problem = kit.ask("write_file", &asked).unwrap_err();
        // Windows has no names with a line break in the first place.
        let is_refused = ["cannot be seen", "cannot be used on Windows"]
            .iter()
            .any(|reason| problem.contains(reason));
        assert!(is_refused, "{name:?}: {problem}");
    }
}

/// Whatever else hangs on a file, such as who may read it, stays with it.
#[cfg(unix)]
#[tokio::test]
async fn a_changed_file_is_still_the_same_file() {
    use std::os::unix::fs::MetadataExt;
    let kit = kit();
    let path = kit.put("open/a.txt", "a long text\n");
    fs::hard_link(&path, kit.path("open/b.txt")).unwrap();
    let before = path.metadata().unwrap().ino();
    for content in ["short\n", "a much longer text than before\n"] {
        let asked = json!({ "path": path, "content": content });
        kit.change("write_file", asked).await.unwrap();
        assert_eq!(path.metadata().unwrap().ino(), before);
        assert_eq!(fs::read_to_string(kit.path("open/b.txt")).unwrap(), content);
    }
    assert_eq!(kit.copies(), [&b"a long text\n"[..], b"short\n"]);
}

#[tokio::test]
async fn lokis_data_is_closed_under_every_name() {
    let kit = kit();
    let path = kit.path("open/notes.txt");
    fs::hard_link(kit.path("data/.env"), &path).unwrap();
    let read = kit.call("read_file", json!({ "path": path })).await;
    assert!(read.is_err(), "{read:?}");
    assert!(
        kit.ask("write_file", &json!({ "path": path, "content": "x" }))
            .is_err()
    );
    let found = kit.call("search_files", json!({ "text": "private" })).await;
    assert_eq!(found.as_deref(), Ok("nothing found"));
    assert_eq!(
        fs::read_to_string(kit.path("data/.env")).unwrap(),
        "KEY=private"
    );
}
