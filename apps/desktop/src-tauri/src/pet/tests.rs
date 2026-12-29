use std::{os::unix::fs::PermissionsExt, path::PathBuf};

use super::*;
use crate::theme::{Avatar, BUILT_IN, Themes, sample_picture};

fn preview(easel: &Easel) -> Avatar {
    let character = serde_json::to_value(easel.character().unwrap()).unwrap();
    serde_json::from_value(character).unwrap()
}

/// A shell script in the place of Codex, with a picture beside it to "draw".
struct Fake {
    folder: tempfile::TempDir,
}

impl Fake {
    fn new(script: &str) -> Self {
        let fake = Self {
            folder: tempfile::tempdir().unwrap(),
        };
        fs::write(fake.at("drawn.png"), sample_picture(8, 8, None)).unwrap();
        let here = fake.folder.path().display();
        fs::write(
            fake.at("codex"),
            format!("#!/bin/sh\nhere='{here}'\n{script}\n"),
        )
        .unwrap();
        fs::set_permissions(fake.at("codex"), fs::Permissions::from_mode(0o755)).unwrap();
        fake
    }

    fn at(&self, name: &str) -> PathBuf {
        self.folder.path().join(name)
    }

    fn read(&self, name: &str) -> String {
        fs::read_to_string(self.at(name)).unwrap_or_default()
    }

    fn begin(&self, easel: &Easel, patience: Duration) {
        let path = self.at("codex").display().to_string();
        let prompt = drawing_prompt("a \"tin\" robot; $(touch hacked)").unwrap();
        easel.begin(CodexProgram { path }, prompt, patience);
    }

    async fn wait_for(&self, name: &str) -> String {
        for _ in 0..500 {
            let text = self.read(name);
            if text.ends_with('\n') {
                return text.trim().to_owned();
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("{name} never came");
    }
}

/// Cutting a sheet takes a minute without optimisation.
async fn finish(easel: &Easel) -> PetView {
    for _ in 0..15_000 {
        let view = easel.view();
        if view.state != PetState::Drawing {
            return view;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("it never ended");
}

async fn outcome_of(script: &str) -> PetView {
    let easel = Easel::default();
    let fake = Fake::new(script);
    fake.begin(&easel, PATIENCE);
    finish(&easel).await
}

fn is_running(process: &str) -> bool {
    let about = std::process::Command::new("ps")
        .args(["-o", "stat=", "-p", process])
        .output()
        .unwrap();
    let about = String::from_utf8_lossy(&about.stdout).trim().to_owned();
    !about.is_empty() && !about.starts_with('Z')
}

async fn ends(process: &str) -> bool {
    for _ in 0..250 {
        if !is_running(process) {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    false
}

#[tokio::test]
async fn draws_in_its_own_folder_and_becomes_a_theme() {
    let fake = Fake::new(
        "cat > \"$here/task\"\necho \"$@\" > \"$here/args\"\npwd > \"$here/where\"\n\
         ls -A > \"$here/found\"\ncp \"$here/drawn.png\" sheet.png",
    );
    let easel = Easel::default();
    assert_eq!(easel.view().state, PetState::Idle);
    assert!(easel.sheet().is_err());
    fake.begin(&easel, PATIENCE);
    assert_eq!(easel.view().state, PetState::Drawing);
    let view = finish(&easel).await;
    assert_eq!((view.state, view.problem), (PetState::Done, None));

    let task = fake.read("task");
    assert!(task.contains("8 columns and 8 rows"));
    assert!(task.contains("2048x2048"));
    assert!(task.contains("Character: a \"tin\" robot; $(touch hacked)."));
    let args = fake.read("args");
    assert!(args.starts_with("exec ") && args.trim_end().ends_with(" -"));
    assert!(args.contains("--sandbox=workspace-write") && !args.contains("bypass"));
    assert!(!args.contains("robot"));
    assert_eq!(fake.read("found"), "", "it starts in an empty folder");
    let place = fake.read("where");
    assert!(!place.trim().is_empty() && !Path::new(place.trim()).exists());

    let data = tempfile::tempdir().unwrap();
    let themes = Themes::new(data.path());
    let sheet = easel.sheet().unwrap();
    let avatar = preview(&easel);
    assert_eq!(avatar.actions.len(), 16);
    assert_eq!(avatar.actions["walk"].row, 7);
    assert_eq!(avatar.actions["tool"].row, 8);
    assert_eq!(avatar.actions["tired"].row, 15);
    let base = themes.get(BUILT_IN).unwrap();
    let made = themes
        .with_character(base, "Bolt".into(), "a tin robot".into(), &sheet)
        .unwrap();
    assert!(!made.built_in);
    assert_eq!(made.manifest.name, "Bolt");
    let (saved, picture) = themes.avatar(&made.id).unwrap();
    assert_eq!(saved, avatar);
    assert_eq!(picture, *sheet);
    easel.clear().await;
    assert_eq!(easel.view().state, PetState::Idle);
}

#[test]
fn a_manual_legacy_draft_only_previews_the_seven_rows_it_has() {
    let easel = Easel::default();
    easel.put(cut_sheet(&sample_picture(4, 7, None)).unwrap());
    let avatar = preview(&easel);
    assert_eq!(avatar.actions.len(), 7);
    assert_eq!(avatar.actions["sad"].row, 6);
    assert!(!avatar.actions.contains_key("walk"));
    assert!(!avatar.actions.contains_key("tool"));
}

#[tokio::test]
async fn says_why_there_is_no_character() {
    for (script, reason) in [
        ("echo 'You have hit your usage limit.' >&2; exit 1", "額度"),
        ("exit 1", "沒有畫完"),
        ("exit 0", "沒有畫出圖片"),
        ("echo nothing > sheet.png", "無法讀取圖片"),
        ("ln -s \"$here/drawn.png\" sheet.png", "沒有畫出圖片"),
    ] {
        let view = outcome_of(script).await;
        assert_eq!(view.state, PetState::Failed, "{script}");
        let problem = view.problem.unwrap();
        assert!(problem.contains(reason), "{script}: {problem}");
    }
}

/// Leaves a helper of its own behind, as the real one may.
const SLOW: &str = "sleep 600 &\necho $! > \"$here/helper\"\necho $$ > \"$here/codex.pid\"\nwait";

#[tokio::test]
async fn cancelling_leaves_no_process() {
    let fake = Fake::new(SLOW);
    let easel = Easel::default();
    fake.begin(&easel, PATIENCE);
    let own = fake.wait_for("codex.pid").await;
    let helper = fake.wait_for("helper").await;
    assert!(is_running(&own) && is_running(&helper));
    // A second one does not start beside it.
    fake.begin(&easel, PATIENCE);
    assert_eq!(fake.read("codex.pid").trim(), own);

    easel.clear().await;
    assert_eq!(easel.view().state, PetState::Idle);
    assert!(ends(&own).await && ends(&helper).await);
}

#[tokio::test]
async fn gives_up_in_the_end() {
    let fake = Fake::new(SLOW);
    let easel = Easel::default();
    fake.begin(&easel, Duration::from_secs(2));
    let view = finish(&easel).await;
    assert_eq!(view.state, PetState::Failed);
    assert!(view.problem.unwrap().contains("太久"));
    assert!(ends(&fake.wait_for("helper").await).await);
}

#[test]
fn a_description_is_needed_and_has_a_limit() {
    assert!(drawing_prompt("  ").is_err());
    assert!(drawing_prompt(&"字".repeat(2_001)).is_err());
    assert!(
        drawing_prompt("一隻松鼠")
            .unwrap()
            .contains("Character: 一隻松鼠.")
    );
}
