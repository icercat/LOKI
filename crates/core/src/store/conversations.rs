use loki_protocol::Conversation;
use rusqlite::{OptionalExtension, Row, params};

use super::{Store, StoreError};
use crate::{new_id, now_ms};

fn read(row: &Row<'_>) -> rusqlite::Result<Conversation> {
    Ok(Conversation {
        id: row.get(0)?,
        title: row.get(1)?,
        created_at: row.get(2)?,
        updated_at: row.get(3)?,
    })
}

impl Store {
    /// Returns the existing empty conversation, if any, instead of piling them up.
    pub fn create_conversation(&self) -> Result<Conversation, StoreError> {
        let connection = self.lock();
        let empty = connection
            .query_row(
                "SELECT id, title, created_at, updated_at FROM conversations c
                 WHERE NOT EXISTS (SELECT 1 FROM turns WHERE conversation_id = c.id)
                 LIMIT 1",
                [],
                read,
            )
            .optional()?;
        if let Some(conversation) = empty {
            return Ok(conversation);
        }
        let now = now_ms();
        let conversation = Conversation {
            id: new_id(),
            title: String::new(),
            created_at: now,
            updated_at: now,
        };
        connection.execute(
            "INSERT INTO conversations (id, title, created_at, updated_at) VALUES (?, '', ?, ?)",
            params![conversation.id, now, now],
        )?;
        Ok(conversation)
    }

    pub fn conversation(&self, id: &str) -> Result<Conversation, StoreError> {
        self.lock()
            .query_row(
                "SELECT id, title, created_at, updated_at FROM conversations WHERE id = ?",
                [id],
                read,
            )
            .optional()?
            .ok_or(StoreError::NotFound)
    }

    /// Most recently used first.
    pub fn conversations(&self) -> Result<Vec<Conversation>, StoreError> {
        let connection = self.lock();
        let mut statement = connection.prepare_cached(
            "SELECT id, title, created_at, updated_at FROM conversations
             ORDER BY updated_at DESC, id DESC",
        )?;
        let rows = statement.query_map([], read)?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub fn delete_conversation(&self, id: &str) -> Result<(), StoreError> {
        match self
            .lock()
            .execute("DELETE FROM conversations WHERE id = ?", [id])?
        {
            0 => Err(StoreError::NotFound),
            _ => Ok(()),
        }
    }
}
