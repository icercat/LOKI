//! One look at the screen of the device that manages this host. That device
//! takes the picture; the model that looks at it belongs to the host.

use loki_core::slots::ModelError;
use serde::Deserialize;
use toml::Table;

use super::model::{self, CODEX};

#[derive(Debug, Deserialize)]
pub struct LookRequest {
    #[serde(default)]
    pub lively: bool,
    #[serde(default)]
    pub threshold: Option<u32>,
    #[serde(default, deserialize_with = "loki_core::slots::read_commentary")]
    pub commentary: Vec<loki_core::slots::Commentary>,
    #[serde(default)]
    pub game: bool,
    #[serde(default)]
    pub game_title: String,
    /// A JPEG in Base64.
    pub picture: String,
    /// Legacy clients only. Used for output deduplication, never as model input.
    #[serde(default)]
    pub said: Vec<String>,
    /// A model that sees pictures, or empty for the one that chats.
    pub model: String,
    /// The service the user agreed to. `None` when they asked for this one look
    /// themselves.
    pub service: Option<String>,
}

/// Where pictures go with these settings. Codex always goes to the same place,
/// so its name says enough.
pub fn service(table: &Table) -> String {
    let settings = model::describe(table, None);
    if settings.kind == CODEX {
        settings.kind
    } else {
        settings.base_url
    }
}

pub fn explain(error: &ModelError) -> String {
    match error {
        ModelError::Unreachable { .. } => "連不到模型".into(),
        ModelError::Unauthorized => "需要重新登入，或更換金鑰".into(),
        ModelError::RateLimited { .. } => "模型服務暫時不接受更多請求".into(),
        ModelError::TimedOut { .. } => "模型太久沒有回應".into(),
        ModelError::Rejected { .. } => "模型沒有接受這張截圖，請確認它看得懂圖片".into(),
        _ => "看不懂模型的回應".into(),
    }
}
