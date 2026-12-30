use loki_protocol::Conversation;
use rusqlite::{OptionalExtension, Row, params};

use super::Sqlite;
use crate::error::Fail;
use loki_core::{StoreError, new_id, now_ms};

fn read(row: &Row<'_>) -> rusqlite::Result<Conversation> {
    Ok(Conversation {
        id: row.get(0)?,
        title: row.get(1)?,
        created_at: row.get(2)?,
        updated_at: row.get(3)?,
    })
}

impl Sqlite {
    pub(super) fn create_conversation(&self) -> Result<Conversation, Fail> {
        let connection = self.lock();
        let empty = connection
            .query_row(
                "SELECT id, title, created_at, updated_at FROM conversations c
                 WHERE NOT EXISTS (SELECT 1 FROM turns WHERE conversation_id = c.id)
                 AND NOT EXISTS (SELECT 1 FROM main.turns WHERE conversation_id = c.id)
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

    pub(super) fn conversation(&self, id: &str) -> Result<Conversation, Fail> {
        self.lock()
            .query_row(
                "SELECT id, title, created_at, updated_at FROM conversations WHERE id = ?",
                [id],
                read,
            )
            .optional()?
            .ok_or_else(|| StoreError::NotFound.into())
    }

    pub(super) fn conversations(&self) -> Result<Vec<Conversation>, Fail> {
        let connection = self.lock();
        let mut statement = connection.prepare_cached(
            "SELECT id, title, created_at, updated_at FROM conversations
             ORDER BY updated_at DESC, id DESC",
        )?;
        let rows = statement.query_map([], read)?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub(super) fn delete_conversation(&self, id: &str) -> Result<(), Fail> {
        match self.lock().execute(
            "DELETE FROM conversations WHERE id = ?1 AND (?2 OR NOT EXISTS (
                SELECT 1 FROM main.turns WHERE conversation_id = ?1 AND finished_at IS NULL
            ))",
            params![id, self.profile.is_none()],
        )? {
            0 => Err(StoreError::NotFound.into()),
            _ => Ok(()),
        }
    }
}
