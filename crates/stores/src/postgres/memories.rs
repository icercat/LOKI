use loki_core::{
    StoreError, new_id, now_ms,
    store::{NewMemory, StoredMemory, Vector, vector_from_bytes, vector_to_bytes},
};
use loki_protocol::TurnView;
use tokio_postgres::Row;

use super::{
    Postgres, clean,
    turns::{SELECT_TURN, read as read_turn, small},
};
use crate::error::Fail;

const SELECT: &str = "SELECT m.id, m.text, t.conversation_id, t.position, m.created_at,
        m.embedder, m.vector
    FROM memories m LEFT JOIN turns t ON t.id = m.turn_id";

fn read(row: &Row) -> Result<StoredMemory, Fail> {
    let conversation: Option<String> = row.try_get(2)?;
    let vector: Option<&[u8]> = row.try_get(6)?;
    Ok(StoredMemory {
        id: row.try_get(0)?,
        text: row.try_get(1)?,
        place: conversation
            .map(|id| Ok::<_, Fail>((id, small(row, 3)?)))
            .transpose()?,
        created_at: row.try_get(4)?,
        embedder: row.try_get(5)?,
        vector: vector_from_bytes(vector.unwrap_or_default()),
    })
}

impl Postgres {
    pub(super) async fn add_memory(
        &self,
        new: &NewMemory<'_>,
    ) -> Result<Option<StoredMemory>, Fail> {
        let client = self.client().await?;
        let id = new_id();
        let vector = new.vector.map(|vector| vector_to_bytes(vector.values));
        client
            .execute(
                "INSERT INTO memories (id, text, turn_id, created_at, embedder, vector)
                 SELECT $1::text, $2::text, $3::text,
                     coalesce((SELECT created_at FROM turns WHERE id = $3), $4::bigint),
                     $5::text, $6::bytea
                 WHERE $3 IS NULL OR EXISTS (SELECT 1 FROM turns WHERE id = $3)
                 ON CONFLICT (turn_id) DO NOTHING",
                &[
                    &id,
                    &clean(new.text),
                    &new.turn_id,
                    &now_ms(),
                    &new.vector.map_or("", |vector| vector.embedder),
                    &vector,
                ],
            )
            .await?;
        client
            .query_opt(&format!("{SELECT} WHERE m.id = $1"), &[&id])
            .await?
            .as_ref()
            .map(read)
            .transpose()
    }

    pub(super) async fn memories(&self) -> Result<Vec<StoredMemory>, Fail> {
        self.client()
            .await?
            .query(
                &format!("{SELECT} WHERE m.replaced_by IS NULL ORDER BY m.created_at, m.id"),
                &[],
            )
            .await?
            .iter()
            .map(read)
            .collect()
    }

    pub(super) async fn set_vector(&self, id: &str, vector: Vector<'_>) -> Result<(), Fail> {
        self.client()
            .await?
            .execute(
                "UPDATE memories SET embedder = $1, vector = $2 WHERE id = $3",
                &[&vector.embedder, &vector_to_bytes(vector.values), &id],
            )
            .await?;
        Ok(())
    }

    pub(super) async fn delete_memory(&self, id: &str) -> Result<(), Fail> {
        match self
            .client()
            .await?
            .execute("DELETE FROM memories WHERE id = $1", &[&id])
            .await?
        {
            0 => Err(StoreError::NotFound.into()),
            _ => Ok(()),
        }
    }

    pub(super) async fn unremembered(
        &self,
        limit: u32,
        include_remarks: bool,
    ) -> Result<Vec<TurnView>, Fail> {
        self.client()
            .await?
            .query(
                &format!(
                    "{SELECT_TURN} WHERE t.status = 'completed' AND ($2 OR t.conversation_id NOT LIKE 'remarks-%')
                AND NOT EXISTS (SELECT 1 FROM memories m WHERE m.turn_id = t.id)
                AND NOT EXISTS (SELECT 1 FROM trace_steps s WHERE s.turn_id = t.id
                    AND s.payload LIKE '%\"kind\":\"tool_requested\"%')
             ORDER BY t.created_at, t.id LIMIT $1"
                ),
                &[&i64::from(limit), &include_remarks],
            )
            .await?
            .iter()
            .map(read_turn)
            .collect()
    }
}
