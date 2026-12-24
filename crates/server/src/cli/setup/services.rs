//! Memory, voice, hearing and search. Each is done by Loki itself, by a
//! service, or not at all.

use std::{path::Path, sync::Arc, time::Duration};

use loki_core::slots::{Embedder, Purpose};
use loki_providers::{build_search, build_slots, try_search};
use loki_server::{HostConfig, change_table, load_secrets};
use toml::Table;

use super::{
    chat::{KeyAnswer, codex, key},
    prompts::{Answer, Leave, Prompts, failed, required, show_progress},
};
use crate::{
    forms::{Key, Service, changed, text, without_tuning},
    parts::{self, Part, bytes_missing},
};

const MEMORY_KEY: &str = "LOKI_MEMORY_API_KEY";
/// A local service may have to load its model first.
const ANSWER: Duration = Duration::from_secs(60);

const OWN: &str = "自己的服務，填網址";
const OFF: &str = "關閉";

fn wrong(error: impl std::fmt::Display) -> Leave {
    Leave::Failed(format!("設定不正確：{error}"))
}

/// How much there is to download, as part of a line.
fn built_in(part: Part, about: &str) -> String {
    match bytes_missing(part) {
        None => format!("內建{about}，這台電腦不支援"),
        Some(0) => format!("內建{about}"),
        Some(bytes) => format!("內建{about}，要下載 {:.1} GB", bytes as f64 / 1e9),
    }
}

/// Where the arrow stands at first: on what is set now.
fn place_of(now: &str, kinds: &[&str]) -> usize {
    kinds.iter().position(|kind| *kind == now).unwrap_or(0)
}

/// Turns on what Loki runs itself, after fetching what is missing.
async fn use_built_in(ui: &mut dyn Prompts, data_dir: &Path, part: Part) -> Answer<()> {
    match bytes_missing(part) {
        None => return Err(Leave::Failed("這台電腦沒有可用的內建版本".into())),
        Some(0) => {
            parts::turn(data_dir, part, parts::BUILT_IN).map_err(wrong)?;
            return Ok(());
        }
        Some(bytes) => {
            let size = bytes as f64 / 1e9;
            if !ui.agree(&format!("現在下載 {size:.1} GB 嗎？中斷後可以從原處繼續"))?
            {
                return Err(Leave::Back);
            }
        }
    }
    let progress = |percent: u64| show_progress(&format!("下載中 {percent}%"));
    let fetched = parts::fetch(data_dir, part, progress).await;
    ui.say("");
    fetched.map_err(|error| Leave::Failed(format!("沒有下載完成：{error}")))?;
    ui.say("下載完成");
    Ok(())
}

fn turned(ui: &mut dyn Prompts, data_dir: &Path, part: Part, kind: &str) -> Answer<()> {
    parts::turn(data_dir, part, kind).map_err(wrong)?;
    ui.say("已儲存");
    Ok(())
}

pub async fn memory(ui: &mut dyn Prompts, data_dir: &Path) -> Answer<()> {
    let config = HostConfig::look(data_dir).map_err(failed)?;
    let kinds = ["built_in", "openai_compatible", "lexical", "off"];
    let lines = [
        built_in(Part::Memory, "，依意思尋找"),
        OWN.to_owned(),
        "比對用字".to_owned(),
        OFF.to_owned(),
    ];
    let now = match text(&config.memory, "kind") {
        "" => "lexical",
        kind => kind,
    };
    match ui.choose("怎麼想起以前的事", &lines, place_of(now, &kinds))? {
        0 => use_built_in(ui, data_dir, Part::Memory).await,
        1 => memory_service(ui, data_dir, &config).await,
        place => turned(ui, data_dir, Part::Memory, kinds[place]),
    }
}

async fn memory_service(ui: &mut dyn Prompts, data_dir: &Path, config: &HostConfig) -> Answer<()> {
    let now = &config.memory;
    let url = ui.text(
        "網址",
        text(now, "base_url"),
        "例如 http://127.0.0.1:11434/v1",
    )?;
    let model = required(
        ui,
        "嵌入模型",
        text(now, "model"),
        "例如 snowflake-arctic-embed2",
    )?;
    let secrets = load_secrets(data_dir).map_err(failed)?;
    let service = |key| Service {
        kind: "openai_compatible",
        base_url: Some(&url),
        model: Some(&model),
        key,
    };
    let own = Part::Memory.own_fields();
    let tuned = without_tuning(now, &model, own);
    let as_before = changed(&tuned, &service(Key::AsBefore), own);
    let is_stored = as_before.contains_key("api_key_env");
    let answer = key(ui, is_stored, true, "不需要金鑰時留空")?;
    let (table, new) = match &answer {
        KeyAnswer::New(key) => (
            changed(&tuned, &service(Key::In(MEMORY_KEY)), own),
            Some((MEMORY_KEY, key.as_str())),
        ),
        KeyAnswer::Stored => (as_before, None),
        KeyAnswer::Without => (changed(&tuned, &service(Key::Without), own), None),
    };
    let embedder = embedder(config, &table, &|name| find(&secrets, new, name))?;
    try_out(&*embedder).await?;
    change_table(data_dir, "memory", &table, new).map_err(wrong)?;
    ui.say("已儲存");
    Ok(())
}

type Secrets = std::collections::HashMap<String, String>;

fn find(secrets: &Secrets, new: Option<(&str, &str)>, name: &str) -> Option<String> {
    match new {
        Some((known, key)) if known == name => Some(key.to_owned()),
        _ => std::env::var(name)
            .ok()
            .or_else(|| secrets.get(name).cloned())
            .filter(|key| !key.is_empty()),
    }
}

fn embedder(
    config: &HostConfig,
    memory: &Table,
    secret: &dyn Fn(&str) -> Option<String>,
) -> Answer<Arc<dyn Embedder>> {
    let no_model = Table::from_iter([("kind".to_owned(), "scripted".into())]);
    let slots = build_slots(&no_model, &config.context, memory, secret)
        .map_err(|error| wrong(error.message))?;
    let memory = slots.memory.ok_or_else(|| wrong("memory"))?;
    Ok(memory.embedder)
}

async fn try_out(embedder: &dyn Embedder) -> Answer<()> {
    let texts = ["你好".to_owned()];
    let answer = tokio::time::timeout(ANSWER, embedder.embed(&texts, Purpose::Query)).await;
    match answer {
        Ok(Ok(_)) => Ok(()),
        Ok(Err(error)) => Err(Leave::Failed(format!("這個模型無法用來找回記憶：{error}"))),
        Err(_) => Err(Leave::Failed("服務太久沒有回應".into())),
    }
}

pub async fn voice(ui: &mut dyn Prompts, data_dir: &Path) -> Answer<()> {
    let config = HostConfig::look(data_dir).map_err(failed)?;
    let lines = [
        built_in(Part::Voice, "，約占 4.4 GB 顯示記憶體"),
        OWN.to_owned(),
        OFF.to_owned(),
    ];
    let start = match text(&config.voice, "kind") {
        "built_in" => 0,
        "" | "off" => 2,
        _ => 1,
    };
    match ui.choose("誰來朗讀", &lines, start)? {
        0 => use_built_in(ui, data_dir, Part::Voice).await,
        1 => {
            let usual = "http://127.0.0.1:8091/v1";
            address(ui, data_dir, Part::Voice, "llama_cpp", usual)
        }
        _ => turned(ui, data_dir, Part::Voice, "off"),
    }
}

pub async fn hearing(ui: &mut dyn Prompts, data_dir: &Path) -> Answer<()> {
    let config = HostConfig::look(data_dir).map_err(failed)?;
    let kinds = ["built_in", "openai_compatible", "codex", "off"];
    let lines = [
        built_in(Part::Hearing, "，不占顯示記憶體"),
        OWN.to_owned(),
        "ChatGPT，錄音會傳給 OpenAI".to_owned(),
        OFF.to_owned(),
    ];
    let now = match text(&config.hearing, "kind") {
        "" => "off",
        kind => kind,
    };
    match ui.choose("誰來聽寫", &lines, place_of(now, &kinds))? {
        0 => use_built_in(ui, data_dir, Part::Hearing).await,
        1 => {
            let usual = "http://127.0.0.1:8092/v1";
            address(ui, data_dir, Part::Hearing, "openai_compatible", usual)
        }
        2 => {
            codex().await?;
            turned(ui, data_dir, Part::Hearing, "codex")
        }
        _ => turned(ui, data_dir, Part::Hearing, "off"),
    }
}

/// A service of one's own that needs nothing but its address.
fn address(
    ui: &mut dyn Prompts,
    data_dir: &Path,
    part: Part,
    kind: &str,
    usual: &str,
) -> Answer<()> {
    let config = HostConfig::look(data_dir).map_err(failed)?;
    let now = part.table(&config);
    let already = match text(now, "base_url") {
        "" => usual,
        url => url,
    };
    let url = required(ui, "網址", already, "")?;
    // Another kind of service at this address was set up by hand.
    let kind = match text(now, "base_url") == url {
        true => text(now, "kind"),
        false => kind,
    };
    let service = Service {
        base_url: Some(&url),
        ..Service::plain(kind)
    };
    let table = changed(now, &service, part.own_fields());
    change_table(data_dir, &part.to_string(), &table, None).map_err(wrong)?;
    ui.say("已儲存");
    Ok(())
}

struct Engine {
    kind: &'static str,
    line: &'static str,
    /// Each has a name of its own, so no key ever goes to another service.
    key: Option<&'static str>,
    help: &'static str,
}

const ENGINES: [Engine; 5] = [
    Engine {
        kind: "exa",
        line: "Exa，沒有金鑰也能用",
        key: Some("LOKI_EXA_API_KEY"),
        help: "可以不填。填了自己的金鑰，短時間內能搜尋更多次",
    },
    Engine {
        kind: "searxng",
        line: "SearXNG，自己架設",
        key: None,
        help: "",
    },
    Engine {
        kind: "brave",
        line: "Brave，需要金鑰",
        key: Some("LOKI_BRAVE_API_KEY"),
        help: "到 https://brave.com/search/api/ 申請",
    },
    Engine {
        kind: "tavily",
        line: "Tavily，需要金鑰",
        key: Some("LOKI_TAVILY_API_KEY"),
        help: "到 https://app.tavily.com 申請",
    },
    Engine {
        kind: "off",
        line: OFF,
        key: None,
        help: "",
    },
];

/// Searches once with the new settings, and keeps the old ones if that fails.
pub async fn search(ui: &mut dyn Prompts, data_dir: &Path) -> Answer<()> {
    let now = HostConfig::look(data_dir).map_err(failed)?.search;
    let lines = ENGINES.map(|engine| engine.line.to_owned());
    let start = ENGINES
        .iter()
        .position(|engine| engine.kind == text(&now, "kind"));
    ui.say("搜尋的文字會傳給你選的服務");
    let engine = &ENGINES[ui.choose("用什麼搜尋網路", &lines, start.unwrap_or(0))?];
    let url = match engine.kind {
        "searxng" => Some(required(
            ui,
            "網址",
            text(&now, "base_url"),
            "SearXNG 的 settings.yml 要在 search.formats 加上 json",
        )?),
        _ => None,
    };
    let secrets = load_secrets(data_dir).map_err(failed)?;
    let (key, new) = search_key(ui, engine, &now, &secrets)?;
    let service = Service {
        base_url: url.as_deref(),
        key,
        ..Service::plain(engine.kind)
    };
    let table = changed(&now, &service, &[]);
    let new = new
        .as_ref()
        .and_then(|key| Some((engine.key?, key.as_str())));
    let searcher = build_search(&table, &|name| find(&secrets, new, name))
        .map_err(|error| wrong(error.message))?;
    if let Some(searcher) = searcher {
        ui.say("正在試著搜尋");
        try_search(&*searcher).await.map_err(Leave::Failed)?;
    }
    change_table(data_dir, "search", &table, new).map_err(wrong)?;
    ui.say("已儲存");
    Ok(())
}

fn search_key(
    ui: &mut dyn Prompts,
    engine: &Engine,
    now: &Table,
    secrets: &Secrets,
) -> Answer<(Key, Option<String>)> {
    let Some(name) = engine.key else {
        return Ok((Key::Without, None));
    };
    // A name written by hand comes first.
    let by_hand = text(now, "kind") == engine.kind && now.contains_key("api_key_env");
    let is_stored = by_hand || find(secrets, None, name).is_some();
    Ok(
        match key(ui, is_stored, engine.kind == "exa", engine.help)? {
            KeyAnswer::New(key) => (Key::In(name), Some(key)),
            KeyAnswer::Stored if by_hand => (Key::AsBefore, None),
            KeyAnswer::Stored => (Key::In(name), None),
            KeyAnswer::Without => (Key::Without, None),
        },
    )
}
