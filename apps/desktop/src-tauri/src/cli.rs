//! Dispatch before starting WebView or notifying the running desktop instance.
use crate::{DATA_DIR_ENV, Shell, notes, prefs::Mode};
use futures::{SinkExt, StreamExt};
use serde_json::{Value, json};
use std::{env, path::PathBuf, time::Duration};
use tokio_tungstenite::{connect_async, tungstenite::Message};

const HELP: &str = "Loki desktop CLI
  loki-desktop.exe --version
  loki-desktop.exe status
  loki-desktop.exe status --versions
  loki-desktop.exe status --reply-check TITLE_PREFIX
  loki-desktop.exe status --context-check TITLE_PREFIX
  loki-desktop.exe memory list
  loki-desktop.exe memory import FILE [--dry-run]
UTF-8 .txt / .md / .json, up to 100 facts of 500 characters each.
Uses the configured host. --dry-run previews locally without connecting.
PowerShell: & .\\loki-desktop.exe --help | Out-Host";

pub fn run() -> Option<i32> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    let first = args.first()?.to_str()?;
    if !matches!(
        first,
        "--version" | "-V" | "--help" | "-h" | "status" | "memory" | "cli"
    ) {
        return None;
    }
    let args = &args[usize::from(first == "cli")..];
    let parts: Vec<_> = args
        .iter()
        .map(|arg| arg.to_str().unwrap_or_default())
        .collect();
    match dispatch(&parts) {
        Ok(result) => {
            println!("{result}");
            Some(0)
        }
        Err(problem) => {
            eprintln!("Loki: {problem}");
            Some(1)
        }
    }
}

enum Command {
    Status,
    Versions,
    CheckReplies { prefix: String, context: bool },
    List,
    Import(Vec<String>),
}

fn dispatch(args: &[&str]) -> Result<String, String> {
    let command = match args {
        [] | ["--help" | "-h"] | ["memory", "--help"] => return Ok(HELP.into()),
        ["--version" | "-V"] => return Ok(format!("Loki {}", env!("CARGO_PKG_VERSION"))),
        ["status"] => Command::Status,
        ["status", "--versions"] => Command::Versions,
        [
            "status",
            check @ ("--reply-check" | "--context-check"),
            prefix,
        ] if !prefix.trim().is_empty() => Command::CheckReplies {
            prefix: prefix.trim().to_owned(),
            context: *check == "--context-check",
        },
        ["memory", "list"] => Command::List,
        ["memory", "import", file, "--dry-run"] | ["memory", "import", "--dry-run", file] => {
            let notes = notes::read(file.as_ref())?;
            return Ok(json!({"dry_run":true,"count":notes.len(),"items":notes}).to_string());
        }
        ["memory", "import", file] if *file != "--dry-run" => {
            Command::Import(notes::read(file.as_ref())?)
        }
        _ => return Err(HELP.into()),
    };
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?;
    runtime
        .block_on(execute(command))
        .map(|value| value.to_string())
}

async fn execute(command: Command) -> Result<Value, String> {
    match (
        env::var_os("LOKI_CLIENT_URL"),
        env::var_os("LOKI_CLIENT_TOKEN"),
    ) {
        (Some(url), Some(token)) => {
            let url = url
                .to_str()
                .filter(|s| s.starts_with("ws://") || s.starts_with("wss://"))
                .ok_or("請使用 ws:// 或 wss:// 位址")?;
            let token = token
                .to_str()
                .filter(|s| !s.is_empty())
                .ok_or("缺少裝置權杖")?;
            return call(url, token, "Loki CLI", command).await;
        }
        (None, None) => {}
        _ => return Err("LOKI_CLIENT_URL 與 LOKI_CLIENT_TOKEN 必須一起設定".into()),
    }
    let folder = env::var_os(DATA_DIR_ENV)
        .map(PathBuf::from)
        .or_else(loki_server::default_data_dir)
        .ok_or("找不到 Loki 資料夾")?;
    // Do not initialize a new host if the intended pairing is unreadable.
    let settings = std::fs::read(folder.join("app.json")).map_err(|_| "請先在桌面版設定主機")?;
    let prefs: crate::prefs::Prefs =
        serde_json::from_slice(&settings).map_err(|_| "無法讀取主機設定")?;
    if prefs.mode == Mode::Embedded
        && !matches!(
            loki_server::presence(&folder),
            loki_server::Presence::Nobody { .. }
        )
    {
        return Err("請先關閉使用此資料夾的內建主機，或使用執行中的視窗匯入".into());
    }
    let mut shell = Shell::new(folder);
    let session = shell.session().await;
    let result = if let Some(error) = session.error {
        Err(error)
    } else if session.mode != prefs.mode
        || session.url != prefs.remote_url && session.mode == Mode::Remote
    {
        Err("主機已切換，請重試".into())
    } else {
        call(&session.url, &session.token, &session.device_name, command).await
    };
    shell.stop_host().await;
    result
}

type Socket =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

async fn ask(socket: &mut Socket, kind: &str, data: Value) -> Result<Value, String> {
    let mut message = json!({"v":1,"request_id":kind,"type":kind});
    if !data.is_null() {
        message["data"] = data;
    }
    socket
        .send(Message::Text(message.to_string().into()))
        .await
        .map_err(|_| "傳送失敗")?;
    while let Some(event) = socket.next().await {
        let Message::Text(text) = event.map_err(|_| "接收失敗")? else {
            continue;
        };
        let mut reply: Value = serde_json::from_str(&text).map_err(|_| "主機回傳格式錯誤")?;
        if reply["type"] == "error" {
            return Err(format!(
                "{} {}",
                reply["data"]["code"].as_str().unwrap_or("error"),
                reply["data"]["message"]
                    .as_str()
                    .unwrap_or("請檢查裝置權限與主機版本")
            ));
        }
        if reply["request_id"] == kind {
            let expected = match kind {
                "hello" => "welcome",
                "status.get" => "status",
                "conversation.open" => "conversation.snapshot",
                _ => kind,
            };
            if reply["type"] != expected {
                return Err("請更新主機並重新連線".into());
            }
            return Ok(reply["data"].take());
        }
    }
    Err("主機已中斷連線".into())
}

/// Only export sizes and counts. Never copy prompts, answers, IDs or choice labels.
fn reply_sizes(turn: &Value) -> Option<Value> {
    let text = turn["reply_text"].as_str()?;
    let mut ui = false;
    let mut choices = Vec::new();
    for line in text.lines().map(str::trim) {
        if line.eq_ignore_ascii_case("```ui") || line.eq_ignore_ascii_case("~~~ui") {
            ui = true;
        } else if line == "```" || line == "~~~" {
            ui = false;
        } else if ui
            && let Ok(item) = serde_json::from_str::<Value>(line)
            && item["type"] == "choices"
            && let Some(options) = item["options"].as_array()
        {
            choices.push(options.len());
        }
    }
    Some(json!({
        "attempt": turn["attempt"].as_u64(),
        "completed": turn["status"] == "completed",
        "reply_chars": text.chars().count(),
        "output_tokens": turn["usage"]["output_tokens"].as_u64(),
        "choice_counts": choices,
    }))
}

// Use the recorded request, not today's configuration. No prompts, model
// reasoning, endpoint, error strings or identifiers leave this diagnostic.
fn trace_limits(trace: &Value) -> Option<Value> {
    let steps = trace["steps"].as_array()?;
    let last = |kind: &str| {
        steps
            .iter()
            .rev()
            .map(|s| &s["detail"])
            .find(|d| d["kind"] == kind)
    };
    let input = last("context_built").unwrap_or(&Value::Null);
    let call = last("model_called").unwrap_or(&Value::Null);
    let end = steps.last()?.get("detail")?;
    let mut limits = json!({
        "estimated_input": input["estimated_tokens"].as_u64(),
        "input_budget": input["budget_tokens"].as_u64(),
        "omitted": input["omitted"].as_u64(),
        "max_output": call["body"]["max_tokens"].as_u64()
            .or_else(|| call["body"]["max_output_tokens"].as_u64()),
        "reasoning_chars": end["reasoning"].as_str().map(|s| s.chars().count()),
        "length_limit": end["finish"] == "length" ||
            end["error"]["detail"] == "the reply was empty (finish: length)",
        "input_too_long": end["error"]["kind"] == "message_too_long",
        "calls": steps.iter().filter(|s| s["detail"]["kind"] == "model_called").count()
    });
    if let Some(info) = input.get("compression").filter(|c| c.is_object()) {
        limits["compression"] = json!({
            "messages": info["messages"].as_u64(),
            "before_tokens": info["before_tokens"].as_u64(),
            "after_tokens": info["after_tokens"].as_u64(),
            "reused": info["reused"].as_bool(),
            "sampled": info["sampled"].as_bool(),
            "excerpt": info["fallback"].is_string(),
            "prompt_tokens": info["usage"]["prompt_tokens"].as_u64(),
            "output_tokens": info["usage"]["output_tokens"].as_u64(),
        });
    }
    Some(limits)
}

async fn check_replies(socket: &mut Socket, prefix: &str, context: bool) -> Result<Value, String> {
    let list = ask(socket, "conversation.list", Value::Null).await?;
    let items = list["items"].as_array().ok_or("無法讀取對話清單")?;
    let mut reports = Vec::new();
    for id in items
        .iter()
        .filter(|item| {
            item["title"]
                .as_str()
                .is_some_and(|t| t.starts_with(prefix))
        })
        .filter_map(|item| item["id"].as_str())
        .take(if context { 1 } else { 2 })
    {
        let snapshot = ask(socket, "conversation.open", json!({"id":id})).await?;
        let turns = snapshot["turns"].as_array().ok_or("無法讀取對話")?;
        let mut attempts = Vec::new();
        for turn in turns.iter().rev().take(3) {
            let Some(mut info) = reply_sizes(turn) else {
                continue;
            };
            if context && let Some(id) = turn["id"].as_str() {
                info["prompt_tokens"] = json!(turn["usage"]["prompt_tokens"].as_u64());
                let trace = ask(socket, "turn.trace", json!({"turn_id":id})).await?;
                info["limits"] = json!(trace_limits(&trace));
            }
            attempts.push(info);
        }
        reports.push(attempts);
    }
    let mut result = json!({"snapshots": reports});
    if context {
        let status = ask(socket, "status.get", Value::Null).await?;
        result["current_context_tokens"] = json!(status["status"]["context_tokens"].as_u64());
    }
    Ok(result)
}

async fn call(url: &str, token: &str, name: &str, command: Command) -> Result<Value, String> {
    tokio::time::timeout(Duration::from_secs(90), async {
        let (mut socket, _) = connect_async(url)
            .await
            .map_err(|_| "無法連線至主機，請檢查位址與網路")?;
        let hello = ask(
            &mut socket,
            "hello",
            json!({"device_name":name,"token":token}),
        )
        .await?;
        let result = match command {
            Command::Status => hello,
            Command::CheckReplies { prefix, context } => {
                check_replies(&mut socket, &prefix, context)
                    .await
                    .map_err(|_| "對話檢查失敗，請確認主機連線".to_owned())?
            }
            Command::Versions => {
                let status = ask(&mut socket, "status.get", Value::Null).await?;
                let version = status["status"]["version"]
                    .as_str()
                    .ok_or("主機未提供版本號")?;
                json!({"client": env!("CARGO_PKG_VERSION"), "server": version})
            }
            Command::List => {
                let list = ask(&mut socket, "memory.list", Value::Null).await?;
                if !list["items"].is_array() {
                    return Err("主機未傳回記憶清單".into());
                }
                json!({"items":list["items"],"source":list["source"]})
            }
            Command::Import(notes) => {
                let response = ask(
                    &mut socket,
                    "settings.form",
                    json!({"action":"memory_import","value":notes}),
                )
                .await?;
                if !response["value"]["added"].is_u64() {
                    return Err("請先更新伺服器".into());
                }
                response["value"].clone()
            }
        };
        let _ = socket.close(None).await;
        Ok(result)
    })
    .await
    .map_err(|_| "主機回應逾時，請查看狀態再重試")?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn context_check_uses_recorded_limits_without_exporting_content() {
        let trace = json!({"steps":[
            {"detail":{"kind":"context_built","estimated_tokens":6000,"budget_tokens":28000,"omitted":1}},
            {"detail":{"kind":"model_called","body":{"messages":["secret"],"max_tokens":2048}}},
            {"detail":{"kind":"failed","reasoning":"private","error":{"detail":"the reply was empty (finish: length)"}}}
        ]});
        assert_eq!(
            trace_limits(&trace),
            Some(json!({
                "estimated_input":6000,"input_budget":28000,"omitted":1,"max_output":2048,
                "reasoning_chars":7,"length_limit":true,"input_too_long":false,"calls":1
            }))
        );
        assert!(trace_limits(&json!({"steps":[]})).is_none());
        let mut compact = trace;
        compact["steps"][0]["detail"]["compression"] = json!({
            "messages":8, "before_tokens":1800, "after_tokens":200, "fallback":"private", "text":"secret"
        });
        let report = trace_limits(&compact).unwrap();
        assert_eq!(report["compression"]["after_tokens"], 200);
        assert_eq!(report["compression"]["excerpt"], true);
        assert!(!report.to_string().contains("private") && !report.to_string().contains("secret"));
    }

    #[test]
    fn reply_check_reports_only_counts_and_completion() {
        let reply = "你好🌙\n```ui\n{\"type\":\"choices\",\"options\":[\"coffee\",\"tea\"]}\n```";
        let input = json!({"status":"completed","user_text":"secret","reply_text":reply,
            "attempt":2,"usage":{"output_tokens":42},"id":"private"});
        assert_eq!(
            reply_sizes(&input),
            Some(json!({
                "completed":true,"attempt":2,"reply_chars":reply.chars().count(),
                "choice_counts":[2],"output_tokens":42
            }))
        );
    }
}
