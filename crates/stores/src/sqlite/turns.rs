use loki_protocol::{StepDetail, TraceStep, TurnStatus, TurnView};
use rusqlite::{Connection, OptionalExtension, Row, Transaction, params};

use super::Sqlite;
use crate::error::{Fail, RawTurn};
use loki_core::{
    StoreError, new_id, now_ms,
    slots::{Role, StoredMessage},
    store::{Accepted, NewTurn, Outcome, title_from},
};

pub(super) const SELECT_TURN: &str =
    "SELECT t.id, t.conversation_id, t.position, t.attempt, t.status,
        u.content, coalesce(a.content, ''), t.device, t.error, t.usage, t.created_at, t.finished_at
    FROM turns t
    JOIN messages u ON u.conversation_id = t.conversation_id
        AND u.position = t.position AND u.role = 'user'
    LEFT JOIN messages a ON a.turn_id = t.id AND a.role = 'assistant'";

pub(super) fn read_raw(row: &Row<'_>) -> rusqlite::Result<RawTurn> {
    Ok(RawTurn {
        status: row.get(4)?,
        error: row.get(8)?,
        usage: row.get(9)?,
        view: TurnView {
            id: row.get(0)?,
            conversation_id: row.get(1)?,
            position: row.get(2)?,
            attempt: row.get(3)?,
            status: TurnStatus::Queued,
            user_text: row.get(5)?,
            reply_text: row.get(6)?,
            device: row.get(7)?,
            error: None,
            usage: None,
            pending: None,
            created_at: row.get(10)?,
            finished_at: row.get(11)?,
        },
    })
}

fn find_turn(connection: &Connection, id: &str) -> Result<Option<TurnView>, Fail> {
    connection
        .prepare_cached(&format!("{SELECT_TURN} WHERE t.id = ?"))?
        .query_row([id], read_raw)
        .optional()?
        .map(TurnView::try_from)
        .transpose()
}

fn insert_step(
    connection: &Connection,
    turn_id: &str,
    created_at: i64,
    detail: StepDetail,
) -> Result<TraceStep, Fail> {
    let seq = connection.query_row(
        "SELECT coalesce(max(seq) + 1, 0) FROM trace_steps WHERE turn_id = ?",
        [turn_id],
        |row| row.get(0),
    )?;
    let step = TraceStep {
        turn_id: turn_id.to_owned(),
        seq,
        elapsed_ms: (now_ms() - created_at).max(0),
        detail,
    };
    connection.execute(
        "INSERT INTO trace_steps (turn_id, seq, elapsed_ms, payload) VALUES (?, ?, ?, ?)",
        params![
            turn_id,
            seq,
            step.elapsed_ms,
            serde_json::to_string(&step.detail)?
        ],
    )?;
    Ok(step)
}

fn save_reply(
    transaction: &Transaction<'_>,
    turn_id: &str,
    text: &str,
    complete: bool,
    staged: bool,
) -> Result<(), Fail> {
    // The lab view performs the same upsert in its INSTEAD OF trigger.
    let insert = "INSERT INTO messages (id, conversation_id, turn_id, position, role, content, complete, created_at)
         SELECT ?, conversation_id, id, position, 'assistant', ?, ?, ? FROM turns WHERE id = ?";
    let update = if staged {
        ""
    } else {
        " ON CONFLICT (turn_id, role) DO UPDATE SET content = excluded.content, complete = excluded.complete"
    };
    transaction.execute(
        &format!("{insert}{update}"),
        params![new_id(), text, complete, now_ms(), turn_id],
    )?;
    Ok(())
}

impl Sqlite {
    fn publish(&self, tx: &Transaction<'_>, id: &str) -> Result<(), Fail> {
        if self.profile.is_none() {
            return Ok(());
        }
        if tx.execute(
            "INSERT INTO main.turns SELECT * FROM temp.turns WHERE id=?1
             AND finished_at IS NOT NULL AND EXISTS (SELECT 1 FROM lab.q_turns WHERE id=?1)",
            [id],
        )? != 1
        {
            return Err(StoreError::NotFound.into());
        }
        tx.execute(
            "INSERT INTO main.messages
             SELECT m.id, m.conversation_id, m.turn_id, t.position, m.role, m.content, m.complete, m.created_at
             FROM lab.q_messages m JOIN main.turns t ON t.id=m.turn_id WHERE m.turn_id=?",
            [id],
        )?;
        tx.execute(
            "INSERT INTO main.trace_steps SELECT * FROM lab.q_steps WHERE turn_id=?",
            [id],
        )?;
        tx.execute(
            "UPDATE main.conversations SET updated_at=max(updated_at,?1)
            WHERE id=(SELECT conversation_id FROM main.turns WHERE id=?2)",
            params![now_ms(), id],
        )?;
        Ok(())
    }

    fn discard_published(&self, connection: &Connection, id: &str) {
        // Only remove the recovery copy after the shared transaction commits.
        if self.profile.is_some()
            && connection
                .execute("DELETE FROM lab.q_turns WHERE id=?", [id])
                .is_err()
        {
            tracing::warn!("queued copy will be cleaned at next startup");
        }
    }

    pub(super) fn append_remark(
        &self,
        id: &str,
        device: &str,
        line: &str,
    ) -> Result<Accepted, Fail> {
        let mut connection = self.lock();
        let tx = connection.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        if let Some(turn) = find_turn(&tx, id)? {
            return Ok(Accepted {
                turn,
                is_new: false,
            });
        }
        let now = now_ms();
        let thread: String = tx
            .query_row(
                "SELECT id FROM conversations WHERE id LIKE 'remarks-%' LIMIT 1",
                [],
                |row| row.get(0),
            )
            .optional()?
            .unwrap_or_else(|| format!("remarks-{}", new_id()));
        tx.execute(
            "INSERT INTO conversations (id, title, created_at, updated_at) VALUES (?1, '主動搭話', ?2, ?2)
             ON CONFLICT (id) DO UPDATE SET updated_at = excluded.updated_at",
            params![thread, now],
        )?;
        tx.execute(
            "INSERT INTO turns (id, conversation_id, position, attempt, device, status, created_at, finished_at)
             SELECT ?1, ?2, coalesce(max(position) + 1, 0), 1, ?3, 'completed', ?4, ?4
             FROM turns WHERE conversation_id = ?2",
            params![id, thread, device, now],
        )?;
        // The history builder pairs each assistant reply with a user slot.
        // This slot is empty because the user did not say anything.
        tx.execute(
            "INSERT INTO messages (id, conversation_id, turn_id, position, role, content, complete, created_at)
             SELECT ?, conversation_id, id, position, 'user', '', 1, ? FROM turns WHERE id = ?",
            params![new_id(), now, id],
        )?;
        save_reply(&tx, id, line, true, self.profile.is_some())?;
        self.publish(&tx, id)?;
        let turn = find_turn(&tx, id)?.ok_or(StoreError::NotFound)?;
        tx.commit()?;
        self.discard_published(&connection, id);
        Ok(Accepted { turn, is_new: true })
    }

    pub(super) fn accept_turn(&self, new: &NewTurn<'_>) -> Result<Accepted, Fail> {
        let mut connection = self.lock();
        let transaction =
            connection.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        if let Some(turn) = find_turn(&transaction, new.turn_id)? {
            return Ok(Accepted {
                turn,
                is_new: false,
            });
        }
        let now = now_ms();
        let updated = transaction.execute(
            "UPDATE conversations SET updated_at = ?, title = CASE title WHEN '' THEN ? ELSE title END
             WHERE id = ?",
            params![now, title_from(new.text), new.conversation_id],
        )?;
        if updated == 0 {
            return Err(StoreError::NotFound.into());
        }
        transaction.execute(
            "INSERT INTO turns (id, conversation_id, position, attempt, device, status, created_at)
             SELECT ?1, ?2, coalesce(max(position) + 1, 0), 1, ?3, 'queued', ?4
             FROM turns WHERE conversation_id = ?2",
            params![new.turn_id, new.conversation_id, new.device, now],
        )?;
        transaction.execute(
            "INSERT INTO messages (id, conversation_id, turn_id, position, role, content, complete, created_at)
             SELECT ?, conversation_id, id, position, 'user', ?, 1, ? FROM turns WHERE id = ?",
            params![new_id(), new.text, now, new.turn_id],
        )?;
        Self::finish_accept(transaction, new.turn_id, new.device, now)
    }

    pub(super) fn accept_retry(
        &self,
        turn_id: &str,
        retry_of: &str,
        device: &str,
    ) -> Result<Accepted, Fail> {
        let mut connection = self.lock();
        let transaction =
            connection.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        if let Some(turn) = find_turn(&transaction, turn_id)? {
            return Ok(Accepted {
                turn,
                is_new: false,
            });
        }
        let previous = find_turn(&transaction, retry_of)?.ok_or(StoreError::NotFound)?;
        let is_latest: bool = transaction.query_row(
            "SELECT NOT EXISTS (SELECT 1 FROM turns
                WHERE conversation_id = ? AND (position, attempt) > (?, ?))",
            params![
                previous.conversation_id,
                previous.position,
                previous.attempt
            ],
            |row| row.get(0),
        )?;
        if !is_latest || !matches!(previous.status, TurnStatus::Failed | TurnStatus::Cancelled) {
            return Err(StoreError::NotRetryable.into());
        }
        let now = now_ms();
        transaction.execute(
            "INSERT INTO turns (id, conversation_id, position, attempt, retry_of, device, status, created_at)
             VALUES (?, ?, ?, ?, ?, ?, 'queued', ?)",
            params![
                turn_id,
                previous.conversation_id,
                previous.position,
                previous.attempt + 1,
                retry_of,
                device,
                now
            ],
        )?;
        transaction.execute(
            "UPDATE conversations SET updated_at = ? WHERE id = ?",
            params![now, previous.conversation_id],
        )?;
        Self::finish_accept(transaction, turn_id, device, now)
    }

    fn finish_accept(
        transaction: Transaction<'_>,
        turn_id: &str,
        device: &str,
        now: i64,
    ) -> Result<Accepted, Fail> {
        let received = StepDetail::Received {
            device: device.to_owned(),
        };
        insert_step(&transaction, turn_id, now, received)?;
        let turn = find_turn(&transaction, turn_id)?.ok_or(StoreError::NotFound)?;
        transaction.commit()?;
        Ok(Accepted { turn, is_new: true })
    }

    pub(super) fn turn(&self, id: &str) -> Result<TurnView, Fail> {
        find_turn(&self.lock(), id)?.ok_or_else(|| StoreError::NotFound.into())
    }

    pub(super) fn turns(&self, conversation_id: &str) -> Result<Vec<TurnView>, Fail> {
        let connection = self.lock();
        let mut statement = connection.prepare_cached(&format!(
            "{SELECT_TURN} WHERE t.conversation_id = ? ORDER BY t.position, t.attempt"
        ))?;
        let rows = statement.query_map([conversation_id], read_raw)?;
        rows.map(|row| TurnView::try_from(row?)).collect()
    }

    pub(super) fn next_queued(&self, conversation_id: &str) -> Result<Option<TurnView>, Fail> {
        self.lock()
            .prepare_cached(&format!(
                "{SELECT_TURN} WHERE t.status = 'queued' AND t.conversation_id = ?
                 ORDER BY t.position, t.attempt LIMIT 1"
            ))?
            .query_row([conversation_id], read_raw)
            .optional()?
            .map(TurnView::try_from)
            .transpose()
    }

    pub(super) fn set_status(&self, turn_id: &str, status: TurnStatus) -> Result<(), Fail> {
        self.lock().execute(
            "UPDATE turns SET status = ? WHERE id = ?",
            params![status.as_str(), turn_id],
        )?;
        Ok(())
    }

    pub(super) fn save_partial(&self, turn_id: &str, text: &str) -> Result<(), Fail> {
        let mut connection = self.lock();
        let transaction =
            connection.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        save_reply(&transaction, turn_id, text, false, self.profile.is_some())?;
        Ok(transaction.commit()?)
    }

    pub(super) fn finish_turn(
        &self,
        turn_id: &str,
        outcome: &Outcome<'_>,
        last_step: StepDetail,
    ) -> Result<(TurnView, TraceStep), Fail> {
        let mut connection = self.lock();
        let transaction =
            connection.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let error = outcome.error.map(serde_json::to_string).transpose()?;
        let usage = outcome
            .usage
            .map(|usage| serde_json::to_string(&usage))
            .transpose()?;
        transaction.execute(
            "UPDATE turns SET status = ?, error = ?, usage = ?, finished_at = ? WHERE id = ?",
            params![outcome.status.as_str(), error, usage, now_ms(), turn_id],
        )?;
        if !outcome.reply.is_empty() {
            let complete = outcome.status == TurnStatus::Completed;
            save_reply(
                &transaction,
                turn_id,
                outcome.reply,
                complete,
                self.profile.is_some(),
            )?;
        }
        let turn = find_turn(&transaction, turn_id)?.ok_or(StoreError::NotFound)?;
        let step = insert_step(&transaction, turn_id, turn.created_at, last_step)?;
        self.publish(&transaction, turn_id)?;
        transaction.commit()?;
        self.discard_published(&connection, turn_id);
        Ok((turn, step))
    }

    pub(super) fn add_step(&self, turn: &TurnView, detail: StepDetail) -> Result<TraceStep, Fail> {
        insert_step(&self.lock(), &turn.id, turn.created_at, detail)
    }

    pub(super) fn trace(&self, turn_id: &str) -> Result<Vec<TraceStep>, Fail> {
        let connection = self.lock();
        let mut statement = connection.prepare_cached(
            "SELECT seq, elapsed_ms, payload FROM trace_steps WHERE turn_id = ? ORDER BY seq",
        )?;
        let rows = statement.query_map([turn_id], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get::<_, String>(2)?))
        })?;
        rows.map(|row| {
            let (seq, elapsed_ms, payload) = row?;
            Ok(TraceStep {
                turn_id: turn_id.to_owned(),
                seq,
                elapsed_ms,
                detail: serde_json::from_str(&payload)?,
            })
        })
        .collect()
    }

    pub(super) fn history_before(
        &self,
        conversation_id: &str,
        position: u32,
    ) -> Result<Vec<StoredMessage>, Fail> {
        let connection = self.lock();
        let mut statement = connection.prepare_cached(
            "SELECT id, role, content, position FROM messages
             WHERE conversation_id = ? AND position < ? AND complete = 1
             ORDER BY position, role = 'assistant'",
        )?;
        let rows = statement.query_map(params![conversation_id, position], |row| {
            Ok(StoredMessage {
                id: row.get(0)?,
                role: match row.get::<_, String>(1)?.as_str() {
                    "user" => Role::User,
                    _ => Role::Assistant,
                },
                content: row.get(2)?,
                position: row.get(3)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub(super) fn unfinished(&self) -> Result<Vec<TurnView>, Fail> {
        let connection = self.lock();
        let mut statement = connection.prepare(&format!(
            "{SELECT_TURN} WHERE t.status NOT IN ('completed', 'failed', 'cancelled')"
        ))?;
        let rows = statement.query_map([], read_raw)?;
        rows.map(|row| TurnView::try_from(row?)).collect()
    }
}
