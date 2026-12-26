//! One local reader for file previews and the installed command line.
use serde::Deserialize;
use std::{collections::HashSet, fs::File, io::Read, path::Path};

#[tauri::command]
pub async fn pick_notes(window: tauri::WebviewWindow) -> Result<Option<Vec<String>>, String> {
    if window.label() != "main" {
        return Err("請從主視窗選擇檔案".into());
    }
    let Some(file) = rfd::AsyncFileDialog::new()
        .set_parent(&window)
        .add_filter("UTF-8 記憶", &["txt", "md", "json"])
        .pick_file()
        .await
    else {
        return Ok(None);
    };
    tokio::task::spawn_blocking(move || read(file.path()))
        .await
        .map_err(|e| e.to_string())?
        .map(Some)
}

pub fn read(path: &Path) -> Result<Vec<String>, String> {
    const MAX: u64 = 1024 * 1024;
    let file = File::open(path).map_err(|e| e.to_string())?;
    if !file.metadata().map_err(|e| e.to_string())?.is_file() {
        return Err("請選擇一般檔案".into());
    }
    let mut bytes = Vec::new();
    file.take(MAX + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 > MAX {
        return Err("檔案上限為 1 MiB".into());
    }
    let body = std::str::from_utf8(&bytes).map_err(|_| "請將檔案另存成 UTF-8")?;
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    parse(&ext, body.trim_start_matches('\u{feff}'))
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Fact {
    Text(String),
    Record { text: String },
}

fn parse(ext: &str, body: &str) -> Result<Vec<String>, String> {
    let mut notes = Vec::new();
    let mut seen = HashSet::new();
    let mut push = |text: &str| -> Result<(), String> {
        let text = text.trim();
        if text.is_empty() || !seen.insert(text.to_owned()) {
            return Ok(());
        }
        if text.contains('\0') || text.chars().count() > 500 {
            return Err(format!(
                "第 {} 則含空字元或超過 500 字，請先分段",
                notes.len() + 1
            ));
        }
        if notes.len() >= 100 {
            return Err("每次最多匯入 100 則，請先分成數個檔案".into());
        }
        notes.push(text.to_owned());
        Ok(())
    };
    match ext {
        "json" => {
            let value: serde_json::Value = serde_json::from_str(body).map_err(|e| e.to_string())?;
            let list = value
                .get("items")
                .or_else(|| value.get("memories"))
                .unwrap_or(&value);
            let facts: Vec<Fact> = serde_json::from_value(list.clone())
                .map_err(|_| "JSON 請使用字串陣列或含 text 的記憶清單")?;
            for fact in facts {
                let (Fact::Text(text) | Fact::Record { text }) = fact;
                if text.trim().is_empty() {
                    return Err("JSON 包含空白記憶".into());
                }
                push(&text)?;
            }
        }
        "txt" => {
            for line in body.lines() {
                push(line)?;
            }
        }
        "md" => {
            let mut paragraph = Vec::new();
            let mut fence = None;
            for line in body.lines().map(str::trim).chain([""]) {
                if let Some(mark) = fence {
                    if line.starts_with(mark) {
                        fence = None;
                    }
                    continue;
                }
                let marker = ["```", "~~~"].into_iter().find(|m| line.starts_with(m));
                let bullet = ["- ", "* ", "+ "]
                    .into_iter()
                    .find_map(|m| line.strip_prefix(m));
                if line.is_empty() || line.starts_with('#') || bullet.is_some() || marker.is_some()
                {
                    push(&paragraph.join(" "))?;
                    paragraph.clear();
                    if matches!(line, "## 資料來源" | "## 參考資料") {
                        break;
                    }
                    fence = marker;
                } else if line.starts_with("https://") || line.starts_with("http://") {
                    continue;
                }
                if let Some(item) = bullet {
                    paragraph.push(item);
                } else if marker.is_none() && !line.starts_with('#') && !line.is_empty() {
                    paragraph.push(line);
                }
            }
        }
        _ => return Err("請選擇 .md、.txt 或 .json 檔案".into()),
    }
    if notes.is_empty() {
        return Err("找不到可匯入的記憶".into());
    }
    Ok(notes)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn files_round_trip_as_facts_only() {
        assert_eq!(
            parse(
                "md",
                "# 筆記\r\n第一段\n第二行\n\n- 抽卡\n- 抽卡\n```rs\ncode\n```\n## 資料來源\n- 引用"
            )
            .unwrap(),
            ["第一段 第二行", "抽卡"]
        );
        assert_eq!(parse("txt", " a \nb\na").unwrap(), ["a", "b"]);
        assert_eq!(
            parse("json", r#"{"items":[{"text":"雨天","id":"a"},"雪天"]}"#).unwrap(),
            ["雨天", "雪天"]
        );
        assert!(parse("json", r#"["a",{}]"#).is_err());
        assert!(parse("txt", &"字".repeat(501)).is_err());
        assert!(
            parse(
                "txt",
                &(0..101).map(|n| format!("{n}\n")).collect::<String>()
            )
            .is_err()
        );
    }
}
