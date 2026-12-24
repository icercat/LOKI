//! Which model one talks to, and where it runs.

use std::path::Path;

use loki_core::slots::ModelError;
use loki_providers::{ANTHROPIC, CodexState, OPENAI, codex_state, list_models};
use loki_server::HostConfig;
use toml::Table;

use super::prompts::{Answer, Leave, Prompts, failed, required};
use crate::{
    forms::{same_address, text},
    model::{OLLAMA, Source, adopt, has_no_list, stored_key},
};

const OTHER_KEY: &str = "填新的金鑰";

pub async fn model(ui: &mut dyn Prompts, data_dir: &Path) -> Answer<()> {
    let now = HostConfig::look(data_dir).map_err(failed)?.model;
    let ollama = list_models(OPENAI, OLLAMA, None).await;
    let found = match &ollama {
        Ok(models) if models.is_empty() => "Ollama，還沒有模型".to_owned(),
        Ok(models) => format!("Ollama，有 {} 個模型", models.len()),
        Err(_) => "Ollama，沒有在執行".to_owned(),
    };
    let lines = [
        found,
        "OpenAI 相容的服務，填網址".to_owned(),
        "Anthropic 相容的服務，填網址".to_owned(),
        "ChatGPT，用 Codex 登入的帳號".to_owned(),
    ];
    let start = match (text(&now, "kind"), text(&now, "base_url")) {
        ("codex", _) => 3,
        (ANTHROPIC, _) => 2,
        (OPENAI, url) if !same_address(url, OLLAMA) => 1,
        _ => 0,
    };
    let (source, models) = match ui.choose("聊天模型在哪裡", &lines, start)? {
        0 => (ollama_source(), ollama.map_err(|_| no_ollama())?),
        1 => service(ui, data_dir, OPENAI, &now).await?,
        2 => service(ui, data_dir, ANTHROPIC, &now).await?,
        _ => (Source::Codex, chatgpt(ui).await?),
    };
    if models.is_empty() {
        return Err(Leave::Failed(no_models(&source).into()));
    }
    let start = models.iter().position(|name| name == text(&now, "model"));
    let place = ui.choose("選一個模型", &models, start.unwrap_or_default())?;
    adopt(data_dir, &models[place], &source)
        .map_err(|error| Leave::Failed(format!("設定不正確：{error}")))?;
    ui.say(&format!("聊天模型換成 {}", models[place]));
    Ok(())
}

fn ollama_source() -> Source {
    Source::Service {
        kind: OPENAI,
        url: OLLAMA.into(),
        key: None,
    }
}

fn no_ollama() -> Leave {
    Leave::Failed(
        "連不到 Ollama，請先開啟。在別台電腦上的話，選 OpenAI 相容的服務，填它的網址".into(),
    )
}

fn no_models(source: &Source) -> &'static str {
    match source {
        Source::Service { url, .. } if url == OLLAMA => {
            "Ollama 還沒有模型，先執行 ollama pull 加上模型名稱"
        }
        _ => "服務目前沒有模型",
    }
}

async fn service(
    ui: &mut dyn Prompts,
    data_dir: &Path,
    kind: &'static str,
    now: &Table,
) -> Answer<(Source, Vec<String>)> {
    let known = match text(now, "kind") == kind {
        true => text(now, "base_url"),
        false => "",
    };
    let example = match kind {
        ANTHROPIC => "例如 https://api.anthropic.com",
        _ => "例如 http://192.168.1.5:11434/v1",
    };
    let url = required(ui, "網址", known, example)?;
    let stored = stored_key(data_dir, &url).map_err(failed)?;
    let key = key(ui, stored.is_some(), true, "不需要金鑰時留空")?;
    let models = {
        let key = match &key {
            KeyAnswer::New(key) => Some(key.as_str()),
            KeyAnswer::Stored => stored.as_deref(),
            KeyAnswer::Without => None,
        };
        list_models(kind, &url, key).await
    };
    let models = match models {
        Err(error) if has_no_list(&error) => {
            let help = "服務沒有提供清單，填它說明中的名稱";
            vec![required(ui, "模型名稱", "", help)?]
        }
        answer => answer.map_err(|error| Leave::Failed(unanswered(&error).into()))?,
    };
    let key = match key {
        KeyAnswer::New(key) => Some(key),
        KeyAnswer::Stored | KeyAnswer::Without => None,
    };
    Ok((Source::Service { kind, url, key }, models))
}

fn unanswered(error: &ModelError) -> &'static str {
    match error {
        ModelError::Unauthorized => "服務不接受這把金鑰",
        ModelError::Unreachable { .. } => "連不到這個網址，請確認服務已經啟動",
        ModelError::TimedOut { .. } => "服務太久沒有回應",
        _ => "這個網址沒有回傳模型清單，請確認網址包含版本，例如 /v1",
    }
}

async fn chatgpt(ui: &mut dyn Prompts) -> Answer<Vec<String>> {
    ui.say("對話會傳給 OpenAI，並計入 ChatGPT 帳號的用量");
    codex().await
}

/// The models of the account, or what is missing.
pub async fn codex() -> Answer<Vec<String>> {
    match codex_state("").await {
        CodexState::Ready { models } => Ok(models),
        CodexState::NoProgram => Err(Leave::Failed("這台電腦還沒有安裝 Codex".into())),
        CodexState::SignedOut => Err(Leave::Failed("請先執行 codex login 登入 ChatGPT".into())),
        CodexState::Failed { detail } => Err(Leave::Failed(format!("Codex 沒有回應：{detail}"))),
    }
}

pub enum KeyAnswer {
    New(String),
    Stored,
    Without,
}

/// A stored key is offered but never shown.
pub fn key(
    ui: &mut dyn Prompts,
    is_stored: bool,
    is_optional: bool,
    help: &str,
) -> Answer<KeyAnswer> {
    if is_stored {
        let lines: Vec<String> = ["用已儲存的金鑰", OTHER_KEY, "不用金鑰"]
            .into_iter()
            .take(if is_optional { 3 } else { 2 })
            .map(str::to_owned)
            .collect();
        match ui.choose("API 金鑰", &lines, 0)? {
            0 => return Ok(KeyAnswer::Stored),
            1 => {}
            _ => return Ok(KeyAnswer::Without),
        }
    }
    match ui.secret("API 金鑰", help)? {
        key if !key.is_empty() => Ok(KeyAnswer::New(key)),
        _ if is_optional => Ok(KeyAnswer::Without),
        _ => Err(Leave::Failed("沒有填金鑰，維持原本的設定".into())),
    }
}
