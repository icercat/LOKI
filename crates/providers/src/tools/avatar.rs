use std::{
    collections::{BTreeSet, HashMap},
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
};

use async_trait::async_trait;
use loki_core::slots::{Tool, ToolError, ToolOutput, ToolSpec};
use serde::Deserialize;
use serde_json::{Value, json};

const MAX_ACTIONS: usize = 24;
const MAX_NAME_CHARS: usize = 32;

/// The avatars on screen now, and what each can do.
#[derive(Default)]
pub struct AvatarStage {
    next: AtomicU64,
    present: Mutex<HashMap<u64, Vec<String>>>,
}

/// One avatar. It leaves the stage when this is dropped.
pub struct OnStage {
    stage: Arc<AvatarStage>,
    id: u64,
}

impl AvatarStage {
    fn present(&self) -> MutexGuard<'_, HashMap<u64, Vec<String>>> {
        self.present.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Names end up in the prompt, so only plain ones are taken.
    pub fn enter(self: &Arc<Self>, actions: Vec<String>) -> OnStage {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let actions = actions
            .into_iter()
            .filter(|name| {
                (1..=MAX_NAME_CHARS).contains(&name.len())
                    && name
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
            })
            .take(MAX_ACTIONS)
            .collect();
        self.present().insert(id, actions);
        OnStage {
            stage: Arc::clone(self),
            id,
        }
    }

    fn actions(&self) -> BTreeSet<String> {
        self.present().values().flatten().cloned().collect()
    }
}

impl Drop for OnStage {
    fn drop(&mut self) {
        self.stage.present().remove(&self.id);
    }
}

pub(super) struct PlayAction(pub Arc<AvatarStage>);

#[derive(Deserialize)]
struct Play {
    action: String,
}

#[async_trait]
impl Tool for PlayAction {
    fn spec(&self) -> Option<ToolSpec> {
        let actions = self.0.actions();
        if actions.is_empty() {
            return None;
        }
        Some(ToolSpec {
            name: "play_action".into(),
            description: "Makes your avatar on the user's desktop play one short animation. \
                          Use it sparingly, when a gesture says more than words, or when the \
                          user asks for it."
                .into(),
            parameters: json!({
                "type": "object",
                "properties": { "action": { "type": "string", "enum": actions } },
                "required": ["action"],
            }),
        })
    }

    async fn call(&self, arguments: Value) -> Result<ToolOutput, ToolError> {
        let Play { action } = super::parse(arguments)?;
        if !self.0.actions().contains(&action) {
            return Err(ToolError(format!("the avatar has no action {action}")));
        }
        Ok(ToolOutput {
            text: format!("playing {action}"),
            play: Some(action),
        })
    }
}
