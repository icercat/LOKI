//! Knowledge is host-owned reference material. It is independent of the
//! memory switch and never needs to send an import to an embedding service.
use crate::host::HostState;
use serde::Deserialize;
use serde_json::{Value, json};

pub(crate) async fn screen(
    store: &dyn loki_core::Store,
    game: &str,
) -> loki_core::slots::GameGuide {
    let mut guide = loki_core::slots::GameGuide::default();
    if !matches!(game, "hsr" | "genshin") {
        return guide;
    }
    let Ok(items) = store.knowledge().await else {
        return guide;
    };
    // Never hand free-form knowledge or personal facts to a background
    // screen request. Intersect exact bundled text with the remaining rows.
    for (source, notes) in loki_core::knowledge::game_groups() {
        let target = match (game, source.as_str()) {
            ("hsr", "hsr") | ("genshin", "genshin") => &mut guide.story,
            ("hsr", "hsr-portraits") => &mut guide.portraits,
            ("hsr", "hsr-draws") | ("genshin", "genshin-draws") => &mut guide.draws,
            _ => continue,
        };
        for note in notes {
            if items
                .iter()
                .any(|entry| entry.source == source && entry.text == note)
            {
                target.push_str(&note);
                target.push('\n');
            }
        }
    }
    guide
}

pub(crate) const ACTIONS: &[&str] = &[
    "knowledge_list",
    "knowledge_import",
    "knowledge_remove",
    "knowledge_move",
    "game_knowledge",
    "game_memory", // Legacy clients may still use this name.
];

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
struct Page {
    query: String,
    offset: usize,
}

fn checked_id(value: &Value) -> Result<&str, String> {
    value
        .as_str()
        .filter(|id| !id.is_empty() && id.len() <= 100 && !id.contains(char::is_control))
        .ok_or_else(|| "找不到指定項目".to_string())
}

fn failed(err: loki_core::StoreError) -> String {
    tracing::warn!(%err, "knowledge storage request failed");
    "知識庫操作失敗，請重新整理後再試。".to_string()
}

pub(crate) async fn request(
    state: &HostState,
    action: &str,
    value: Value,
) -> Result<Value, String> {
    let store = state.engine.store();
    match action {
        "knowledge_list" => {
            let page: Page = serde_json::from_value(value).map_err(|_| "搜尋格式不正確")?;
            if page.query.chars().count() > 500 || page.query.contains('\0') {
                return Err("搜尋字詞過長或含無效字元".into());
            }
            let entries = store.knowledge().await.map_err(failed)?;
            let results = loki_core::knowledge::search(&entries, page.query.trim());
            let total = results.len();
            let items=results.into_iter().skip(page.offset).take(50).map(|note|json!({
                "id":note.id,"text":note.text,"source":note.source,"created_at":note.created_at
            })).collect::<Vec<_>>();
            Ok(json!({"items":items,"total":total}))
        }
        "knowledge_remove" => {
            let removed = store
                .remove_knowledge(checked_id(&value)?)
                .await
                .map_err(failed)?;
            Ok(json!({"removed":removed}))
        }
        "knowledge_move" => {
            let id = checked_id(&value)?;
            let memories = state
                .engine
                .memories()
                .ok_or("請先啟用記憶再搬移個人筆記")?;
            let moved = memories.move_to_knowledge(id).await.map_err(failed)?;
            Ok(json!({"moved":moved}))
        }
        "game_memory" | "game_knowledge" | "knowledge_import" => {
            let (source, mut texts) = if action == "knowledge_import" {
                let texts: Vec<String> =
                    serde_json::from_value(value).map_err(|_| "匯入格式無效")?;
                ("manual".to_owned(), texts)
            } else {
                let id = checked_id(&value)?;
                loki_core::knowledge::game_groups()
                    .into_iter()
                    .find(|(key, _)| key == id)
                    .ok_or("找不到指定的遊戲筆記")?
            };
            if !(1..=100).contains(&texts.len()) {
                return Err("一次可新增 1 到 100 則知識".into());
            }
            for text in &mut texts {
                *text = text.trim().to_string();
                if text.is_empty() || text.contains('\0') || text.chars().count() > 500 {
                    return Err("每則知識須為 1 到 500 字，請檢查內容".into());
                }
            }
            let added = store.add_knowledge(&source, &texts).await.map_err(failed)?;
            Ok(json!({"added":added,"skipped":texts.len()-added}))
        }
        _ => Err("未知的知識庫操作".into()),
    }
}
