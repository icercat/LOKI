//! The lines of the menu: every part with how it stands.

use std::net::SocketAddr;

use loki_providers::{ANTHROPIC, OPENAI};
use loki_server::HostConfig;
use toml::Table;
use unicode_width::UnicodeWidthStr;

use crate::{
    forms::text,
    model::OLLAMA,
    parts::{BUILT_IN, Part},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum Page {
    Model,
    Memory,
    Voice,
    Hearing,
    Search,
    Files,
    /// Whether other devices can connect at all.
    Network,
    Device,
    Service,
}

impl Page {
    pub fn title(self) -> &'static str {
        match self {
            Self::Model => "聊天模型",
            Self::Memory => "記憶",
            Self::Voice => "朗讀",
            Self::Hearing => "聽寫",
            Self::Search => "搜尋",
            Self::Files => "檔案",
            Self::Network => "其他裝置",
            Self::Device => "新增裝置",
            Self::Service => "隨 Windows 啟動",
        }
    }
}

/// Everything the menu shows, read anew every time it does.
pub struct Overview {
    pub config: HostConfig,
    /// Parts that are turned on but still have to be downloaded.
    pub missing: Vec<Part>,
    pub devices: usize,
    /// Where the host listens or would, which the environment may decide.
    pub listen: SocketAddr,
    /// `None` where there is no Windows to start with.
    pub starts_with_windows: Option<bool>,
}

impl Overview {
    pub fn pages(&self) -> Vec<Page> {
        let everywhere = [
            Page::Model,
            Page::Memory,
            Page::Voice,
            Page::Hearing,
            Page::Search,
            Page::Files,
            Page::Network,
            Page::Device,
        ];
        let service = self.starts_with_windows.map(|_| Page::Service);
        everywhere.into_iter().chain(service).collect()
    }

    pub fn lines(&self) -> Vec<String> {
        let pages = self.pages();
        let widest = pages.iter().map(|page| page.title().width()).max();
        pages
            .iter()
            .map(|page| {
                let gap = widest.unwrap_or_default() + 2 - page.title().width();
                format!("{}{}{}", page.title(), " ".repeat(gap), self.state(*page))
            })
            .collect()
    }

    fn state(&self, page: Page) -> String {
        match page {
            Page::Model => model(&self.config.model),
            Page::Memory => self.part(Part::Memory),
            Page::Voice => self.part(Part::Voice),
            Page::Hearing => self.part(Part::Hearing),
            Page::Search => search(&self.config).into(),
            Page::Files => files(&self.config),
            Page::Network => match self.listen.ip().is_loopback() {
                true => "只有這台電腦能連線".into(),
                false => "私人網路裡的裝置可以連線".into(),
            },
            Page::Device => match self.devices {
                0 => "還沒有裝置".into(),
                count => format!("已加入 {count} 台"),
            },
            Page::Service => match self.starts_with_windows {
                Some(true) => "開啟".into(),
                _ => "關閉".into(),
            },
        }
    }

    fn part(&self, part: Part) -> String {
        let kind = match text(part.table(&self.config), "kind") {
            "" if part == Part::Memory => "lexical",
            "" => "off",
            kind => kind,
        };
        let is_missing = kind == BUILT_IN && self.missing.contains(&part);
        match kind {
            _ if is_missing => "內建，還沒有下載",
            BUILT_IN => "內建",
            "off" => "關閉",
            "lexical" => "比對用字",
            "codex" => "ChatGPT",
            _ => "自己的服務",
        }
        .into()
    }
}

fn model(table: &Table) -> String {
    let name = text(table, "model");
    match text(table, "kind") {
        "codex" => format!("{name}（ChatGPT）"),
        OPENAI if text(table, "base_url") == OLLAMA => format!("{name}（Ollama）"),
        OPENAI | ANTHROPIC => name.to_owned(),
        _ => "還沒有選擇".into(),
    }
}

fn search(config: &HostConfig) -> &'static str {
    if !config.tools.enabled || !config.tools.web {
        return "關閉";
    }
    match text(&config.search, "kind") {
        "" | "exa" => "Exa",
        "searxng" => "SearXNG",
        "brave" => "Brave",
        "tavily" => "Tavily",
        _ => "關閉",
    }
}

fn files(config: &HostConfig) -> String {
    match config.tools.folders.len() {
        0 => "沒有開放的資料夾".into(),
        _ if !config.tools.enabled => "關閉".into(),
        count if config.tools.write => format!("{count} 個資料夾，可以修改"),
        count => format!("{count} 個資料夾，只能讀取"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn overview(change: impl FnOnce(&mut HostConfig)) -> Overview {
        let folder = tempfile::tempdir().unwrap();
        let mut config = HostConfig::look(folder.path()).unwrap();
        change(&mut config);
        Overview {
            listen: config.server.listen,
            config,
            missing: vec![Part::Voice],
            devices: 0,
            starts_with_windows: Some(false),
        }
    }

    #[test]
    fn a_new_config_reads_as_not_set_up() {
        let overview = overview(|_| {});
        let states = [
            (Page::Model, "還沒有選擇"),
            (Page::Memory, "比對用字"),
            (Page::Voice, "關閉"),
            (Page::Search, "Exa"),
            (Page::Files, "沒有開放的資料夾"),
            (Page::Network, "只有這台電腦能連線"),
            (Page::Device, "還沒有裝置"),
            (Page::Service, "關閉"),
        ];
        for (page, state) in states {
            assert_eq!(overview.state(page), state);
        }
    }

    #[test]
    fn what_was_changed_shows() {
        let overview = overview(|config| {
            config.model = toml::from_str(&format!(
                "kind = \"openai_compatible\"\nmodel = \"m\"\nbase_url = \"{OLLAMA}\""
            ))
            .unwrap();
            config.voice = toml::from_str("kind = \"built_in\"").unwrap();
            config.tools.folders = vec!["/notes".into()];
            config.tools.write = true;
            config.server.listen = "0.0.0.0:1".parse().unwrap();
        });
        assert_eq!(overview.state(Page::Model), "m（Ollama）");
        assert_eq!(overview.state(Page::Voice), "內建，還沒有下載");
        assert_eq!(overview.state(Page::Files), "1 個資料夾，可以修改");
        assert_eq!(overview.state(Page::Network), "私人網路裡的裝置可以連線");
    }

    #[test]
    fn states_stand_below_each_other() {
        let mut overview = overview(|_| {});
        let column = |line: &String| {
            let (title, _) = line.split_once("  ").unwrap();
            let state = line[title.len()..].trim_start();
            line.width() - state.width()
        };
        let columns: Vec<usize> = overview.lines().iter().map(column).collect();
        assert!(
            columns.iter().all(|column| *column == columns[0]),
            "{columns:?}"
        );
        overview.starts_with_windows = None;
        assert!(!overview.pages().contains(&Page::Service));
    }
}
