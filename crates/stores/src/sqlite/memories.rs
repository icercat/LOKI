use loki_core::{
    StoreError, new_id, now_ms,
    store::{NewMemory, StoredMemory, Vector, vector_from_bytes, vector_to_bytes},
};
use loki_protocol::TurnView;
use rusqlite::{OptionalExtension, Row, params};

use super::{
    Sqlite,
    turns::{SELECT_TURN, read_raw},
};
use crate::error::Fail;

const SELECT: &str = "SELECT m.id, m.text, t.conversation_id, t.position, m.created_at,
        m.embedder, m.vector
    FROM memories m LEFT JOIN turns t ON t.id = m.turn_id";
const PREVIEW_SELECT: &str = "SELECT m.id, m.text, t.conversation_id, t.position, m.created_at,
        coalesce(q.embedder, ''), q.vector
    FROM main.memories m LEFT JOIN main.turns t ON t.id = m.turn_id
    LEFT JOIN lab.q_vectors q ON q.id=m.id";

fn index_preview(
    connection: &rusqlite::Connection,
    id: &str,
    vector: Vector<'_>,
) -> Result<(), Fail> {
    connection.execute(
        "INSERT OR REPLACE INTO lab.q_vectors(id, embedder, vector)
         SELECT id, ?2, ?3 FROM main.memories WHERE id=?1",
        params![id, vector.embedder, vector_to_bytes(vector.values)],
    )?;
    Ok(())
}

fn read(row: &Row<'_>) -> rusqlite::Result<StoredMemory> {
    let conversation: Option<String> = row.get(2)?;
    let position: Option<u32> = row.get(3)?;
    let vector: Option<Vec<u8>> = row.get(6)?;
    Ok(StoredMemory {
        id: row.get(0)?,
        text: row.get(1)?,
        place: conversation.zip(position),
        created_at: row.get(4)?,
        embedder: row.get(5)?,
        vector: vector_from_bytes(&vector.unwrap_or_default()),
    })
}

impl Sqlite {
    fn memory_selection(&self) -> &'static str {
        if self.profile.is_some() {
            PREVIEW_SELECT
        } else {
            SELECT
        }
    }

    pub(super) fn add_memory(&self, new: &NewMemory<'_>) -> Result<Option<StoredMemory>, Fail> {
        let mut connection = self.lock();
        let tx = connection.transaction()?;
        let id = new_id();
        let native = new.vector.filter(|_| self.profile.is_none());
        let added = tx.execute(
            "INSERT INTO memories (id, text, turn_id, created_at, embedder, vector)
             SELECT ?1, ?2, ?3, coalesce((SELECT created_at FROM turns WHERE id = ?3), ?4), ?5, ?6
             WHERE ?3 IS NULL OR EXISTS (SELECT 1 FROM turns WHERE id = ?3)
             ON CONFLICT (turn_id) DO NOTHING",
            params![
                id,
                new.text,
                new.turn_id,
                now_ms(),
                native.map_or("", |vector| vector.embedder),
                native.map(|vector| vector_to_bytes(vector.values)),
            ],
        )?;
        if added == 0 {
            return Ok(None);
        }
        if self.profile.is_some()
            && let Some(vector) = new.vector
        {
            index_preview(&tx, &id, vector)?;
        }
        let result = tx
            .query_row(
                &format!("{} WHERE m.id = ?", self.memory_selection()),
                [id],
                read,
            )
            .optional()?;
        tx.commit()?;
        Ok(result)
    }

    pub(super) fn memories(&self) -> Result<Vec<StoredMemory>, Fail> {
        let connection = self.lock();
        let mut statement = connection.prepare(&format!(
            "{} WHERE m.replaced_by IS NULL ORDER BY m.created_at, m.id",
            self.memory_selection()
        ))?;
        let rows = statement.query_map([], read)?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub(super) fn set_vector(&self, id: &str, vector: Vector<'_>) -> Result<(), Fail> {
        if self.profile.is_some() {
            return index_preview(&self.lock(), id, vector);
        }
        self.lock().execute(
            "UPDATE memories SET embedder = ?, vector = ? WHERE id = ?",
            params![vector.embedder, vector_to_bytes(vector.values), id],
        )?;
        Ok(())
    }

    pub(super) fn delete_memory(&self, id: &str) -> Result<(), Fail> {
        match self
            .lock()
            .execute("DELETE FROM memories WHERE id = ?", [id])?
        {
            0 => Err(StoreError::NotFound.into()),
            _ => Ok(()),
        }
    }

    pub(super) fn unremembered(
        &self,
        limit: u32,
        include_remarks: bool,
    ) -> Result<Vec<TurnView>, Fail> {
        let connection = self.lock();
        let mut statement = connection.prepare(&format!(
            "{SELECT_TURN} WHERE t.status = 'completed' AND (? OR t.conversation_id NOT LIKE 'remarks-%')
                AND NOT EXISTS (SELECT 1 FROM memories m WHERE m.turn_id = t.id)
                AND NOT EXISTS (SELECT 1 FROM trace_steps s WHERE s.turn_id = t.id
                    AND s.payload LIKE '%\"kind\":\"tool_requested\"%')
             ORDER BY t.created_at, t.id LIMIT ?"
        ))?;
        let rows = statement.query_map(params![include_remarks, limit], read_raw)?;
        rows.map(|row| TurnView::try_from(row?)).collect()
    }
}
