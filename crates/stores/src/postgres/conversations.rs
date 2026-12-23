use loki_core::{StoreError, new_id, now_ms};
use loki_protocol::Conversation;
use tokio_postgres::Row;

use super::Postgres;
use crate::error::Fail;

fn read(row: &Row) -> Result<Conversation, Fail> {
    Ok(Conversation {
        id: row.try_get(0)?,
        title: row.try_get(1)?,
        created_at: row.try_get(2)?,
        updated_at: row.try_get(3)?,
    })
}

impl Postgres {
    pub(super) async fn create_conversation(&self) -> Result<Conversation, Fail> {
        let client = self.client().await?;
        let empty = client
            .query_opt(
                "SELECT id, title, created_at, updated_at FROM conversations c
                 WHERE NOT EXISTS (SELECT 1 FROM turns WHERE conversation_id = c.id)
                 LIMIT 1",
                &[],
            )
            .await?;
        if let Some(row) = empty {
            return read(&row);
        }
        let now = now_ms();
        let conversation = Conversation {
            id: new_id(),
            title: String::new(),
            created_at: now,
            updated_at: now,
        };
        client
            .execute(
                "INSERT INTO conversations (id, title, created_at, updated_at)
                 VALUES ($1, '', $2, $2)",
                &[&conversation.id, &now],
            )
            .await?;
        Ok(conversation)
    }

    pub(super) async fn conversation(&self, id: &str) -> Result<Conversation, Fail> {
        let row = self
            .client()
            .await?
            .query_opt(
                "SELECT id, title, created_at, updated_at FROM conversations WHERE id = $1",
                &[&id],
            )
            .await?;
        read(&row.ok_or(StoreError::NotFound)?)
    }

    pub(super) async fn conversations(&self) -> Result<Vec<Conversation>, Fail> {
        self.client()
            .await?
            .query(
                "SELECT id, title, created_at, updated_at FROM conversations
                 ORDER BY updated_at DESC, id DESC",
                &[],
            )
            .await?
            .iter()
            .map(read)
            .collect()
    }

    pub(super) async fn delete_conversation(&self, id: &str) -> Result<(), Fail> {
        match self
            .client()
            .await?
            .execute("DELETE FROM conversations WHERE id = $1", &[&id])
            .await?
        {
            0 => Err(StoreError::NotFound.into()),
            _ => Ok(()),
        }
    }
}
