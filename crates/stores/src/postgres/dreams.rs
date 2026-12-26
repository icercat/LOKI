use deadpool_postgres::{GenericClient, Transaction};
use loki_core::{
    StoreError, new_id, now_ms,
    store::{LastDream, NewChange, Said, pair},
};
use loki_protocol::{DreamChange, DreamKind, DreamReport, Memory};
use tokio_postgres::Row;

use super::{Postgres, clean};
use crate::{
    dreams::{Change, kind_name, kind_named},
    error::Fail,
};

fn memory(row: &Row) -> Result<Memory, Fail> {
    Ok(Memory {
        id: row.try_get(0)?,
        text: row.try_get(1)?,
        created_at: row.try_get(2)?,
    })
}

/// Memories that were merged into `successor`, or the one named `other`.
async fn others(
    client: &impl GenericClient,
    successor: &str,
    other: Option<&str>,
) -> Result<Vec<Memory>, Fail> {
    client
        .query(
            "SELECT id, text, created_at FROM memories
             WHERE CASE WHEN $2::text IS NULL THEN replaced_by = $1 ELSE id = $2 END
             ORDER BY created_at, id",
            &[&successor, &other],
        )
        .await?
        .iter()
        .map(memory)
        .collect()
}

/// When it was made, if it is a fact that still counts. Held until the end of
/// the transaction, so it cannot be forgotten halfway.
async fn known_at(transaction: &Transaction<'_>, id: &str) -> Result<Option<i64>, Fail> {
    Ok(transaction
        .query_opt(
            "SELECT created_at FROM memories
             WHERE id = $1 AND turn_id IS NULL AND replaced_by IS NULL FOR UPDATE",
            &[&id],
        )
        .await?
        .map(|row| row.try_get(0))
        .transpose()?)
}

async fn add_fact(transaction: &Transaction<'_>, text: &str, at: i64) -> Result<String, Fail> {
    let id = new_id();
    transaction
        .execute(
            "INSERT INTO memories (id, text, created_at) VALUES ($1, $2, $3)",
            &[&id, &clean(text), &at],
        )
        .await?;
    Ok(id)
}

/// `None` when what it is about has been deleted since.
async fn carry_out<'a>(
    transaction: &Transaction<'_>,
    change: &'a NewChange,
) -> Result<Option<Change<'a>>, Fail> {
    match change {
        NewChange::Add {
            text,
            turn_id,
            quote,
            at,
        } => {
            let was_said = transaction
                .query_opt("SELECT 1 FROM turns WHERE id = $1 FOR SHARE", &[turn_id])
                .await?
                .is_some();
            if !was_said {
                return Ok(None);
            }
            Ok(Some(Change {
                kind: DreamKind::Added,
                memory: add_fact(transaction, text, *at).await?,
                other: None,
                turn: Some(turn_id),
                because: quote,
            }))
        }
        NewChange::Merge { text, originals } => {
            let mut latest = 0;
            for id in originals {
                let Some(at) = known_at(transaction, id).await? else {
                    return Ok(None);
                };
                latest = latest.max(at);
            }
            let memory = add_fact(transaction, text, latest).await?;
            transaction
                .execute(
                    "UPDATE memories SET replaced_by = $1 WHERE id = ANY($2)",
                    &[&memory, originals],
                )
                .await?;
            Ok(Some(Change {
                kind: DreamKind::Merged,
                memory,
                other: None,
                turn: None,
                because: "",
            }))
        }
        NewChange::Conflict { one, other, why } => {
            let first = known_at(transaction, one).await?;
            if first.is_none() || known_at(transaction, other).await?.is_none() {
                return Ok(None);
            }
            Ok(Some(Change {
                kind: DreamKind::Conflict,
                memory: one.clone(),
                other: Some(other),
                turn: None,
                because: why,
            }))
        }
    }
}

impl Postgres {
    pub(super) async fn last_dream(&self) -> Result<Option<LastDream>, Fail> {
        self.client()
            .await?
            .query_opt(
                "SELECT created_at, heard_until FROM dreams ORDER BY created_at DESC, id DESC LIMIT 1",
                &[],
            )
            .await?
            .map(|row| {
                Ok(LastDream {
                    at: row.try_get(0)?,
                    heard_until: row.try_get(1)?,
                })
            })
            .transpose()
    }

    pub(super) async fn said_since(&self, since: i64, limit: u32) -> Result<Vec<Said>, Fail> {
        self.client()
            .await?
            .query(
                "SELECT turn_id, content, created_at FROM messages
                 WHERE role = 'user' AND conversation_id NOT LIKE 'remarks-%' AND created_at > $1 ORDER BY created_at, id LIMIT $2",
                &[&since, &i64::from(limit)],
            )
            .await?
            .iter()
            .map(|row| {
                Ok(Said {
                    turn_id: row.try_get(0)?,
                    text: row.try_get(1)?,
                    at: row.try_get(2)?,
                })
            })
            .collect()
    }

    /// What a merge made of a memory stands apart from the same ones.
    pub(super) async fn kept_apart(&self) -> Result<Vec<(String, String)>, Fail> {
        self.client()
            .await?
            .query(
                "WITH RECURSIVE
                     apart(one, other) AS (
                         SELECT one_id, other_id FROM kept_apart
                         UNION SELECT memory_id, other_id FROM dream_changes
                         WHERE other_id IS NOT NULL
                     ),
                     became(id, now) AS (
                         SELECT id, id FROM memories WHERE turn_id IS NULL
                         UNION ALL SELECT became.id, memories.replaced_by
                         FROM became JOIN memories ON memories.id = became.now
                         WHERE memories.replaced_by IS NOT NULL
                     )
                 SELECT DISTINCT a.now, b.now FROM apart
                 JOIN became a ON a.id = apart.one
                 JOIN became b ON b.id = apart.other",
                &[],
            )
            .await?
            .iter()
            .map(|row| Ok(pair(row.try_get(0)?, row.try_get(1)?)))
            .collect()
    }

    pub(super) async fn save_dream(
        &self,
        heard_until: i64,
        changes: &[NewChange],
    ) -> Result<DreamReport, Fail> {
        let mut client = self.client().await?;
        let transaction = client.transaction().await?;
        let (dream, now) = (new_id(), now_ms());
        // After a clock that was ahead, this one is the last all the same.
        transaction
            .execute(
                "UPDATE dreams SET created_at = $1 - 1, heard_until = least(heard_until, $1)
                 WHERE created_at >= $1",
                &[&now],
            )
            .await?;
        transaction
            .execute(
                "INSERT INTO dreams (id, created_at, heard_until) VALUES ($1, $2, $3)",
                &[&dream, &now, &heard_until],
            )
            .await?;
        let mut report = DreamReport::default();
        for change in changes {
            let Some(done) = carry_out(&transaction, change).await? else {
                continue;
            };
            transaction
                .execute(
                    "INSERT INTO dream_changes
                         (id, dream_id, kind, memory_id, other_id, turn_id, because)
                     VALUES ($1, $2, $3, $4, $5, $6, $7)",
                    &[
                        &new_id(),
                        &dream,
                        &kind_name(done.kind),
                        &done.memory,
                        &done.other,
                        &done.turn,
                        &clean(done.because),
                    ],
                )
                .await?;
            done.count_in(&mut report);
        }
        transaction.commit().await?;
        Ok(report)
    }

    pub(super) async fn dream_changes(&self, limit: u32) -> Result<Vec<DreamChange>, Fail> {
        let client = self.client().await?;
        let rows = client
            .query(
                "SELECT m.id, m.text, m.created_at, c.id, c.kind, c.because, d.created_at, c.other_id
                 FROM dream_changes c
                 JOIN dreams d ON d.id = c.dream_id
                 JOIN memories m ON m.id = c.memory_id
                 LEFT JOIN memories o ON o.id = c.other_id
                 WHERE m.replaced_by IS NULL AND o.replaced_by IS NULL
                 ORDER BY c.kind = 'conflict' DESC, d.created_at DESC, c.id LIMIT $1",
                &[&i64::from(limit)],
            )
            .await?;
        let mut changes = Vec::with_capacity(rows.len());
        for row in &rows {
            let memory = memory(row)?;
            let other: Option<&str> = row.try_get(7)?;
            changes.push(DreamChange {
                id: row.try_get(3)?,
                kind: kind_named(row.try_get(4)?)?,
                at: row.try_get(6)?,
                others: others(&client, &memory.id, other).await?,
                because: row.try_get(5)?,
                memory,
            });
        }
        Ok(changes)
    }

    pub(super) async fn undo_change(&self, id: &str) -> Result<(), Fail> {
        let mut client = self.client().await?;
        let transaction = client.transaction().await?;
        let row = transaction
            .query_opt(
                "SELECT c.kind, c.memory_id, c.other_id FROM dream_changes c
                 JOIN memories m ON m.id = c.memory_id
                 WHERE c.id = $1 AND m.replaced_by IS NULL FOR UPDATE",
                &[&id],
            )
            .await?
            .ok_or(StoreError::NotFound)?;
        let kind = kind_named(row.try_get(0)?)?;
        let memory: String = row.try_get(1)?;
        let other: Option<String> = row.try_get(2)?;
        let apart: Vec<String> = match kind {
            DreamKind::Added => Vec::new(),
            DreamKind::Merged => others(&transaction, &memory, None)
                .await?
                .into_iter()
                .map(|memory| memory.id)
                .collect(),
            DreamKind::Conflict => [memory.clone()].into_iter().chain(other).collect(),
        };
        for (index, one) in apart.iter().enumerate() {
            for other in &apart[index + 1..] {
                let (one, other) = pair(one, other);
                transaction
                    .execute(
                        "INSERT INTO kept_apart (one_id, other_id) VALUES ($1, $2)
                         ON CONFLICT DO NOTHING",
                        &[&one, &other],
                    )
                    .await?;
            }
        }
        if kind == DreamKind::Conflict {
            transaction
                .execute("DELETE FROM dream_changes WHERE id = $1", &[&id])
                .await?;
        } else {
            // Freed first, or they would be deleted together with it.
            transaction
                .execute(
                    "UPDATE memories SET replaced_by = NULL WHERE replaced_by = $1",
                    &[&memory],
                )
                .await?;
            transaction
                .execute("DELETE FROM memories WHERE id = $1", &[&memory])
                .await?;
        }
        Ok(transaction.commit().await?)
    }
}
