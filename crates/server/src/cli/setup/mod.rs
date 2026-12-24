//! The settings as a menu in the terminal, for a computer without the app.

mod chat;
mod overview;
mod places;
mod prompts;
mod services;

use std::{fs, io::IsTerminal, path::Path};

use loki_server::{
    Action, HostConfig, OnlyOne, Presence, SECRETS_FILE, TRAY_LOCK_FILE, is_outdated,
    open_configured_store, presence,
};

use self::{
    overview::{Overview, Page},
    prompts::{Answer, Leave, Prompts, Terminal, failed},
};
use crate::{Outcome, parts, remote};

#[derive(clap::Args)]
pub struct SetupOptions {
    /// Go straight to one part.
    part: Option<Page>,
    /// Keep the window open at the end until Enter is pressed.
    #[arg(long, hide = true)]
    pause: bool,
}

/// Whether there is somebody to answer, on both ends.
pub fn has_terminal() -> bool {
    std::io::stdin().is_terminal()
        && std::io::stdout().is_terminal()
        && std::io::stderr().is_terminal()
}

pub async fn open(data_dir: &Path, options: SetupOptions) -> Outcome {
    if !has_terminal() {
        return Err("setup needs a terminal; scripts can use: loki-server config set".into());
    }
    let mut ui = Terminal::new();
    let before = fingerprint(data_dir);
    let outcome = match options.part {
        Some(page) => visit(&mut ui, data_dir, page).await,
        None => menu(&mut ui, data_dir, "完成").await,
    };
    let is_changed = before != fingerprint(data_dir);
    let outcome = match outcome {
        Err(Leave::Failed(problem)) => Err(problem.into()),
        // Ctrl+C asks for no more questions.
        Err(Leave::Quit) => {
            if is_changed {
                ui.say("更改會在 Loki 重新啟動後生效");
            }
            return Ok(());
        }
        Ok(()) | Err(Leave::Back) => finish(&mut ui, data_dir, is_changed),
    };
    if options.pause {
        if let Err(problem) = &outcome {
            ui.say(&format!("{problem}"));
        }
        let _ = ui.text("按 Enter 關閉視窗", "", "");
        return Ok(());
    }
    outcome
}

/// The first time somebody starts Loki. `false` when they would rather not go
/// on, or when a host runs already by the end of it.
pub async fn welcome(data_dir: &Path) -> Result<bool, Box<dyn std::error::Error>> {
    let mut ui = Terminal::new();
    ui.say("先選好聊天模型，其他的之後都能再改");
    match menu(&mut ui, data_dir, "啟動 Loki").await {
        Ok(()) | Err(Leave::Back) => {}
        Err(Leave::Quit) => return Ok(false),
        Err(Leave::Failed(problem)) => return Err(problem.into()),
    }
    if matches!(presence(data_dir), Presence::Server(_)) {
        ui.say("Loki 已經在執行");
        return Ok(false);
    }
    Ok(true)
}

/// What a host in the app does not know yet. One of its own says so itself.
fn fingerprint(data_dir: &Path) -> [Option<Vec<u8>>; 2] {
    [HostConfig::path(data_dir), data_dir.join(SECRETS_FILE)].map(|path| fs::read(path).ok())
}

async fn overview(data_dir: &Path) -> Answer<Overview> {
    let config = HostConfig::look(data_dir).map_err(failed)?;
    // Looking for devices makes the database, which can wait until there are any.
    let devices = match HostConfig::path(data_dir).exists() {
        true => count_devices(data_dir).await,
        false => 0,
    };
    Ok(Overview {
        listen: places::fixed_listen().unwrap_or(config.server.listen),
        config,
        missing: parts::missing(data_dir).map_err(failed)?,
        devices,
        starts_with_windows: places::starts_with_windows(),
    })
}

async fn count_devices(data_dir: &Path) -> usize {
    match open_configured_store(data_dir).await {
        Ok(store) => store.devices().await.map_or(0, |devices| devices.len()),
        Err(_) => 0,
    }
}

async fn menu(ui: &mut dyn Prompts, data_dir: &Path, last_line: &str) -> Answer<()> {
    let mut place = 0;
    loop {
        let overview = overview(data_dir).await?;
        let pages = overview.pages();
        let lines: Vec<String> = overview
            .lines()
            .into_iter()
            .chain([last_line.to_owned()])
            .collect();
        place = ui.choose("Loki 設定", &lines, place)?;
        let Some(page) = pages.get(place) else {
            return Ok(());
        };
        match visit(ui, data_dir, *page).await {
            Ok(()) | Err(Leave::Back) => {}
            Err(Leave::Failed(problem)) => ui.say(&problem),
            Err(Leave::Quit) => return Err(Leave::Quit),
        }
    }
}

async fn visit(ui: &mut dyn Prompts, data_dir: &Path, page: Page) -> Answer<()> {
    match page {
        Page::Model => chat::model(ui, data_dir).await,
        Page::Memory => services::memory(ui, data_dir).await,
        Page::Voice => services::voice(ui, data_dir).await,
        Page::Hearing => services::hearing(ui, data_dir).await,
        Page::Search => services::search(ui, data_dir).await,
        Page::Files => places::files(ui, data_dir),
        Page::Network => places::network(ui, data_dir),
        Page::Device => places::device(ui, data_dir).await,
        Page::Service => places::service(ui, data_dir),
    }
}

/// Offers what makes the changes count.
fn finish(ui: &mut dyn Prompts, data_dir: &Path, is_changed: bool) -> Outcome {
    match presence(data_dir) {
        Presence::Server(_) if is_outdated(data_dir) => {
            if !matches!(ui.agree("要重新啟動 Loki，讓更改生效嗎？"), Ok(true)) {
                ui.say("更改會在 Loki 重新啟動後生效");
                return Ok(());
            }
            remote::request(data_dir, Action::Restart)?;
            ui.say("Loki 已經重新啟動");
        }
        Presence::App if is_changed => ui.say("重新開啟 Loki App 後生效"),
        // The icon in the taskbar starts it by itself.
        Presence::Nobody { .. } if !OnlyOne::is_taken(&data_dir.join(TRAY_LOCK_FILE)) => {
            ui.say("執行 loki-server 就會啟動 Loki");
        }
        _ => {}
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use loki_server::get_setting;

    use super::{prompts::tests::Script, *};

    #[tokio::test]
    async fn one_goes_through_the_menu_and_comes_back() {
        let folder = tempfile::tempdir().unwrap();
        let folder = folder.path();
        let notes = tempfile::tempdir().unwrap();
        let path: &'static str = notes.path().display().to_string().leak();
        let mut ui = Script::new(&[
            "記憶",
            "關閉",
            "搜尋",
            "關閉",
            "檔案",
            "加入資料夾",
            path,
            "允許修改",
            "返回",
            "其他裝置",
            "私人網路",
            "新增裝置",
            "筆電",
            "完成",
        ]);
        menu(&mut ui, folder, "完成").await.unwrap();
        assert!(ui.answers.is_empty());
        let get = |setting: &str| get_setting(folder, Some(setting)).unwrap();
        assert_eq!(get("memory.kind"), "off");
        assert_eq!(get("search.kind"), "off");
        assert_eq!(get("tools.write"), "true");
        assert_eq!(get("server.listen"), "0.0.0.0:25654");
        assert_eq!(count_devices(folder).await, 1);
        assert!(ui.said.iter().any(|line| line.starts_with("權杖")));
    }

    #[tokio::test]
    async fn looking_around_changes_nothing() {
        let folder = tempfile::tempdir().unwrap();
        let mut ui = Script::new(&["聽寫"]);
        let left = menu(&mut ui, folder.path(), "完成").await;
        assert_eq!(left, Err(Leave::Back));
        assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 0);
    }
}
