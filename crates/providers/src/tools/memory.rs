use std::{fmt::Write, sync::Arc};

use async_trait::async_trait;
use loki_core::{
    Memories,
    memory::{MemoryError, day_of},
    slots::{Permission, Tool, ToolError, ToolOutput, ToolSpec},
};
use serde::Deserialize;
use serde_json::Value;

const MAX_FACT_CHARS: usize = 500;

pub(super) struct Remember(pub Arc<Memories>);
pub(super) struct Recall(pub Arc<Memories>);
pub(super) struct Forget(pub Arc<Memories>);

#[derive(Deserialize)]
struct Text {
    text: String,
}

#[derive(Deserialize)]
struct Query {
    query: String,
}

fn failed(error: impl Into<MemoryError>) -> ToolError {
    ToolError(error.into().to_string())
}

#[async_trait]
impl Tool for Remember {
    fn spec(&self) -> Option<ToolSpec> {
        super::spec(
            "remember",
            "Keeps one fact for every future conversation. Use it when the user asks you to \
             remember something, or states a lasting preference or fact about themselves. \
             Never keep passwords, keys or other secrets.",
            &[(
                "text",
                "One complete sentence that makes sense on its own, in the user's language.",
            )],
        )
    }

    async fn call(&self, arguments: Value) -> Result<ToolOutput, ToolError> {
        let Text { text } = super::parse(arguments)?;
        let text = text.trim();
        if text.is_empty() || text.chars().count() > MAX_FACT_CHARS {
            return Err(ToolError(format!(
                "text must have 1 to {MAX_FACT_CHARS} characters"
            )));
        }
        let (known, _) = self.0.list().await.map_err(failed)?;
        if known.iter().any(|memory| memory.text == text) {
            return Ok("already remembered".to_owned().into());
        }
        self.0.remember(text).await.map_err(failed)?;
        Ok(format!("remembered: {text}").into())
    }
}

#[async_trait]
impl Tool for Recall {
    fn spec(&self) -> Option<ToolSpec> {
        super::spec(
            "recall",
            "Searches what the user asked you to remember and all earlier conversations. \
             Use it when the user refers to something that is not in this conversation.",
            &[("query", "What to look for, in the user's language.")],
        )
    }

    async fn call(&self, arguments: Value) -> Result<ToolOutput, ToolError> {
        let Query { query } = super::parse(arguments)?;
        let found = self.0.recall(query.trim()).await.map_err(failed)?;
        if found.is_empty() {
            return Ok("nothing found".to_owned().into());
        }
        let mut text = String::new();
        for memory in found {
            let _ = writeln!(text, "[{}] {}\n", day_of(memory.created_at), memory.text);
        }
        Ok(text.trim_end().to_owned().into())
    }
}

#[async_trait]
impl Tool for Forget {
    fn spec(&self) -> Option<ToolSpec> {
        super::spec(
            "forget",
            "Deletes one remembered fact, when the user asks for it. \
             Past conversations stay until the user deletes them.",
            &[("text", "The remembered sentence, exactly as it was kept.")],
        )
    }

    fn permission(&self, _: &Value) -> Result<Permission, ToolError> {
        Ok(Permission::User)
    }

    async fn call(&self, arguments: Value) -> Result<ToolOutput, ToolError> {
        let Text { text } = super::parse(arguments)?;
        let (known, _) = self.0.list().await.map_err(failed)?;
        // Exact, because the user agreed to delete this sentence and no other.
        let memory = known
            .iter()
            .find(|memory| memory.text == text.trim())
            .ok_or_else(|| {
                ToolError("no remembered fact has exactly this text; use recall first".into())
            })?;
        self.0.forget(&memory.id).await.map_err(failed)?;
        Ok(format!("forgot: {}", memory.text).into())
    }
}
