use loki_core::{
    StoreError, new_id, now_ms,
    store::{LastDream, NewChange, Said, pair},
};
use loki_protocol::{DreamChange, DreamKind, DreamReport, Memory};
use rusqlite::{Connection, OptionalExtension, Row, Transaction, params};

use super::Sqlite;
use crate::{
    dreams::{Change, kind_name, kind_named},
    error::Fail,
};

fn memory(row: &Row<'_>) -> rusqlite::Result<Memory> {
    Ok(Memory {
        id: row.get(0)?,
        text: row.get(1)?,
        created_at: row.get(2)?,
    })
}

/// Memories that were merged into `successor`, or the one named `other`.
fn others(
    connection: &Connection,
    successor: &str,
    other: Option<&str>,
) -> rusqlite::Result<Vec<Memory>> {
    let mut statement = connection.prepare_cached(
        "SELECT id, text, created_at FROM memories
         WHERE CASE WHEN ?2 IS NULL THEN replaced_by = ?1 ELSE id = ?2 END
         ORDER BY created_at, id",
    )?;
    statement
        .query_map(params![successor, other], memory)?
        .collect()
}

fn is_known(transaction: &Transaction<'_>, id: &str) -> rusqlite::Result<bool> {
    transaction.query_row(
        "SELECT EXISTS (SELECT 1 FROM memories
             WHERE id = ? AND turn_id IS NULL AND replaced_by IS NULL)",
        [id],
        |row| row.get(0),
    )
}

fn add_fact(transaction: &Transaction<'_>, text: &str, at: i64) -> rusqlite::Result<String> {
    let id = new_id();
    transaction.execute(
        "INSERT INTO memories (id, text, created_at) VALUES (?, ?, ?)",
        params![id, text, at],
    )?;
    Ok(id)
}

/// `None` when what it is about has been deleted since.
fn carry_out<'a>(
    transaction: &Transaction<'_>,
    change: &'a NewChange,
) -> rusqlite::Result<Option<Change<'a>>> {
    match change {
        NewChange::Add {
            text,
            turn_id,
            quote,
            at,
        } => {
            let was_said: bool = transaction.query_row(
                "SELECT EXISTS (SELECT 1 FROM turns WHERE id = ?)",
                [turn_id],
                |row| row.get(0),
            )?;
            if !was_said {
                return Ok(None);
            }
            Ok(Some(Change {
                kind: DreamKind::Added,
                memory: add_fact(transaction, text, *at)?,
                other: None,
                turn: Some(turn_id),
                because: quote,
            }))
        }
        NewChange::Merge { text, originals } => {
            let mut latest = 0;
            for id in originals {
                if !is_known(transaction, id)? {
                    return Ok(None);
                }
                let at: i64 = transaction.query_row(
                    "SELECT created_at FROM memories WHERE id = ?",
                    [id],
                    |row| row.get(0),
                )?;
                latest = latest.max(at);
            }
            let memory = add_fact(transaction, text, latest)?;
            for id in originals {
                transaction.execute(
                    "UPDATE memories SET replaced_by = ? WHERE id = ?",
                    params![memory, id],
                )?;
            }
            Ok(Some(Change {
                kind: DreamKind::Merged,
                memory,
                other: None,
                turn: None,
                because: "",
            }))
        }
        NewChange::Conflict { one, other, why } => {
            if !is_known(transaction, one)? || !is_known(transaction, other)? {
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

impl Sqlite {
    pub(super) fn last_dream(&self) -> Result<Option<LastDream>, Fail> {
        Ok(self
            .lock()
            .query_row(
                "SELECT created_at, heard_until FROM dreams ORDER BY created_at DESC, id DESC LIMIT 1",
                [],
                |row| {
                    Ok(LastDream {
                        at: row.get(0)?,
                        heard_until: row.get(1)?,
                    })
                },
            )
            .optional()?)
    }

    pub(super) fn said_since(&self, since: i64, limit: u32) -> Result<Vec<Said>, Fail> {
        let connection = self.lock();
        let mut statement = connection.prepare(
            "SELECT turn_id, content, created_at FROM messages
             WHERE role = 'user' AND conversation_id NOT LIKE 'remarks-%' AND created_at > ? ORDER BY created_at, id LIMIT ?",
        )?;
        let rows = statement.query_map(params![since, limit], |row| {
            Ok(Said {
                turn_id: row.get(0)?,
                text: row.get(1)?,
                at: row.get(2)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// What a merge made of a memory stands apart from the same ones.
    pub(super) fn kept_apart(&self) -> Result<Vec<(String, String)>, Fail> {
        let connection = self.lock();
        let mut statement = connection.prepare(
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
        )?;
        let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
        rows.map(|row| {
            let (one, other): (String, String) = row?;
            Ok(pair(&one, &other))
        })
        .collect()
    }

    pub(super) fn save_dream(
        &self,
        heard_until: i64,
        changes: &[NewChange],
    ) -> Result<DreamReport, Fail> {
        let mut connection = self.lock();
        let transaction = connection.transaction()?;
        let (dream, now) = (new_id(), now_ms());
        // After a clock that was ahead, this one is the last all the same.
        transaction.execute(
            "UPDATE dreams SET created_at = ?1 - 1, heard_until = min(heard_until, ?1)
             WHERE created_at >= ?1",
            [now],
        )?;
        transaction.execute(
            "INSERT INTO dreams (id, created_at, heard_until) VALUES (?, ?, ?)",
            params![dream, now, heard_until],
        )?;
        let mut report = DreamReport::default();
        for change in changes {
            let Some(done) = carry_out(&transaction, change)? else {
                continue;
            };
            transaction.execute(
                "INSERT INTO dream_changes (id, dream_id, kind, memory_id, other_id, turn_id, because)
                 VALUES (?, ?, ?, ?, ?, ?, ?)",
                params![
                    new_id(),
                    dream,
                    kind_name(done.kind),
                    done.memory,
                    done.other,
                    done.turn,
                    done.because
                ],
            )?;
            done.count_in(&mut report);
        }
        transaction.commit()?;
        Ok(report)
    }

    pub(super) fn dream_changes(&self, limit: u32) -> Result<Vec<DreamChange>, Fail> {
        let connection = self.lock();
        let mut statement = connection.prepare(
            "SELECT m.id, m.text, m.created_at, c.id, c.kind, c.because, d.created_at, c.other_id
             FROM dream_changes c
             JOIN dreams d ON d.id = c.dream_id
             JOIN memories m ON m.id = c.memory_id
             LEFT JOIN memories o ON o.id = c.other_id
             WHERE m.replaced_by IS NULL AND o.replaced_by IS NULL
             ORDER BY c.kind = 'conflict' DESC, d.created_at DESC, c.id LIMIT ?",
        )?;
        let mut rows = statement.query([limit])?;
        let mut changes = Vec::new();
        while let Some(row) = rows.next()? {
            let kind = kind_named(&row.get::<_, String>(4)?)?;
            let memory = memory(row)?;
            let other: Option<String> = row.get(7)?;
            changes.push(DreamChange {
                id: row.get(3)?,
                kind,
                at: row.get(6)?,
                others: others(&connection, &memory.id, other.as_deref())?,
                because: row.get(5)?,
                memory,
            });
        }
        Ok(changes)
    }

    pub(super) fn undo_change(&self, id: &str) -> Result<(), Fail> {
        let mut connection = self.lock();
        let transaction = connection.transaction()?;
        let (kind, memory, other): (String, String, Option<String>) = transaction
            .query_row(
                "SELECT c.kind, c.memory_id, c.other_id FROM dream_changes c
                 JOIN memories m ON m.id = c.memory_id
                 WHERE c.id = ? AND m.replaced_by IS NULL",
                [id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()?
            .ok_or(StoreError::NotFound)?;
        let apart: Vec<String> = match kind_named(&kind)? {
            DreamKind::Added => Vec::new(),
            DreamKind::Merged => others(&transaction, &memory, None)?
                .into_iter()
                .map(|memory| memory.id)
                .collect(),
            DreamKind::Conflict => [memory.clone()].into_iter().chain(other).collect(),
        };
        for (index, one) in apart.iter().enumerate() {
            for other in &apart[index + 1..] {
                let (one, other) = pair(one, other);
                transaction.execute(
                    "INSERT INTO kept_apart (one_id, other_id) VALUES (?, ?) ON CONFLICT DO NOTHING",
                    [one, other],
                )?;
            }
        }
        if kind == kind_name(DreamKind::Conflict) {
            transaction.execute("DELETE FROM dream_changes WHERE id = ?", [id])?;
        } else {
            // Freed first, or they would be deleted together with it.
            transaction.execute(
                "UPDATE memories SET replaced_by = NULL WHERE replaced_by = ?",
                [&memory],
            )?;
            transaction.execute("DELETE FROM memories WHERE id = ?", [&memory])?;
        }
        Ok(transaction.commit()?)
    }
}
