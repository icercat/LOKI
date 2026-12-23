use loki_protocol::{
    ErrorKind, Stage, StepDetail, TraceStep, TurnError, TurnStatus, TurnView, Usage,
};
use rusqlite::{Connection, OptionalExtension, Row, Transaction, params};

use super::{Store, StoreError};
use crate::{
    new_id, now_ms,
    slots::{Role, StoredMessage},
};

const TITLE_CHARS: usize = 28;

const SELECT_TURN: &str = "SELECT t.id, t.conversation_id, t.position, t.attempt, t.status,
        u.content, coalesce(a.content, ''), t.device, t.error, t.usage, t.created_at, t.finished_at
    FROM turns t
    JOIN messages u ON u.conversation_id = t.conversation_id
        AND u.position = t.position AND u.role = 'user'
    LEFT JOIN messages a ON a.turn_id = t.id AND a.role = 'assistant'";

pub struct NewTurn<'a> {
    pub turn_id: &'a str,
    pub conversation_id: &'a str,
    pub text: &'a str,
    pub device: &'a str,
}

pub struct Accepted {
    pub turn: TurnView,
    /// False when the same `turn_id` had already been accepted.
    pub is_new: bool,
}

/// How a turn ended.
pub struct Outcome<'a> {
    pub status: TurnStatus,
    pub reply: &'a str,
    pub error: Option<&'a TurnError>,
    pub usage: Option<Usage>,
}

struct RawTurn {
    view: TurnView,
    status: String,
    error: Option<String>,
    usage: Option<String>,
}

fn read_raw(row: &Row<'_>) -> rusqlite::Result<RawTurn> {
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
            created_at: row.get(10)?,
            finished_at: row.get(11)?,
        },
    })
}

impl TryFrom<RawTurn> for TurnView {
    type Error = StoreError;

    fn try_from(raw: RawTurn) -> Result<Self, StoreError> {
        Ok(TurnView {
            status: TurnStatus::parse(&raw.status)
                .ok_or_else(|| StoreError::Corrupt(format!("turn status {}", raw.status)))?,
            error: raw.error.as_deref().map(serde_json::from_str).transpose()?,
            usage: raw.usage.as_deref().map(serde_json::from_str).transpose()?,
            ..raw.view
        })
    }
}

fn find_turn(connection: &Connection, id: &str) -> Result<Option<TurnView>, StoreError> {
    connection
        .prepare_cached(&format!("{SELECT_TURN} WHERE t.id = ?"))?
        .query_row([id], read_raw)
        .optional()?
        .map(TurnView::try_from)
        .transpose()
}

fn title_from(text: &str) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= TITLE_CHARS {
        return line;
    }
    let mut title: String = line.chars().take(TITLE_CHARS).collect();
    title.push('…');
    title
}

fn insert_step(
    connection: &Connection,
    turn_id: &str,
    created_at: i64,
    detail: StepDetail,
) -> Result<TraceStep, StoreError> {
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
) -> Result<(), StoreError> {
    transaction.execute(
        "INSERT INTO messages (id, conversation_id, turn_id, position, role, content, complete, created_at)
         SELECT ?, conversation_id, id, position, 'assistant', ?, ?, ? FROM turns WHERE id = ?
         ON CONFLICT (turn_id, role) DO UPDATE SET content = excluded.content, complete = excluded.complete",
        params![new_id(), text, complete, now_ms(), turn_id],
    )?;
    Ok(())
}

impl Store {
    /// Saves the message, its turn and the first trace step together.
    pub fn accept_turn(&self, new: &NewTurn<'_>) -> Result<Accepted, StoreError> {
        let mut connection = self.lock();
        let transaction = connection.transaction()?;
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
            return Err(StoreError::NotFound);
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

    /// Only the last turn of a conversation, and only after it failed or was stopped.
    pub fn accept_retry(
        &self,
        turn_id: &str,
        retry_of: &str,
        device: &str,
    ) -> Result<Accepted, StoreError> {
        let mut connection = self.lock();
        let transaction = connection.transaction()?;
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
            return Err(StoreError::NotRetryable);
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
    ) -> Result<Accepted, StoreError> {
        let received = StepDetail::Received {
            device: device.to_owned(),
        };
        insert_step(&transaction, turn_id, now, received)?;
        let turn = find_turn(&transaction, turn_id)?.ok_or(StoreError::NotFound)?;
        transaction.commit()?;
        Ok(Accepted { turn, is_new: true })
    }

    pub fn turn(&self, id: &str) -> Result<TurnView, StoreError> {
        find_turn(&self.lock(), id)?.ok_or(StoreError::NotFound)
    }

    pub fn turns(&self, conversation_id: &str) -> Result<Vec<TurnView>, StoreError> {
        let connection = self.lock();
        let mut statement = connection.prepare_cached(&format!(
            "{SELECT_TURN} WHERE t.conversation_id = ? ORDER BY t.position, t.attempt"
        ))?;
        let rows = statement.query_map([conversation_id], read_raw)?;
        rows.map(|row| TurnView::try_from(row?)).collect()
    }

    pub fn next_queued(&self, conversation_id: &str) -> Result<Option<TurnView>, StoreError> {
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

    pub fn set_status(&self, turn_id: &str, status: TurnStatus) -> Result<(), StoreError> {
        self.lock().execute(
            "UPDATE turns SET status = ? WHERE id = ?",
            params![status.as_str(), turn_id],
        )?;
        Ok(())
    }

    /// Keeps a partial reply so a crash loses at most the last moment.
    pub fn save_partial(&self, turn_id: &str, text: &str) -> Result<(), StoreError> {
        let mut connection = self.lock();
        let transaction = connection.transaction()?;
        save_reply(&transaction, turn_id, text, false)?;
        Ok(transaction.commit()?)
    }

    /// Saves the reply, the final status and the last trace step together.
    pub fn finish_turn(
        &self,
        turn_id: &str,
        outcome: &Outcome<'_>,
        last_step: StepDetail,
    ) -> Result<(TurnView, TraceStep), StoreError> {
        let mut connection = self.lock();
        let transaction = connection.transaction()?;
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
            save_reply(&transaction, turn_id, outcome.reply, complete)?;
        }
        let turn = find_turn(&transaction, turn_id)?.ok_or(StoreError::NotFound)?;
        let step = insert_step(&transaction, turn_id, turn.created_at, last_step)?;
        transaction.commit()?;
        Ok((turn, step))
    }

    pub fn add_step(&self, turn: &TurnView, detail: StepDetail) -> Result<TraceStep, StoreError> {
        insert_step(&self.lock(), &turn.id, turn.created_at, detail)
    }

    pub fn trace(&self, turn_id: &str) -> Result<Vec<TraceStep>, StoreError> {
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

    /// What the model may see for a turn at `position`: every earlier user
    /// message, and earlier replies that finished. Ordered by position, so a
    /// message queued behind this one never leaks in.
    pub fn history_before(
        &self,
        conversation_id: &str,
        position: u32,
    ) -> Result<Vec<StoredMessage>, StoreError> {
        let connection = self.lock();
        let mut statement = connection.prepare_cached(
            "SELECT id, role, content FROM messages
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
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Marks turns that a previous run of the host never finished. Call only
    /// while holding the data folder lock.
    pub fn fail_unfinished(&self) -> Result<usize, StoreError> {
        let unfinished: Vec<TurnView> = {
            let connection = self.lock();
            let mut statement = connection.prepare(&format!(
                "{SELECT_TURN} WHERE t.status NOT IN ('completed', 'failed', 'cancelled')"
            ))?;
            let rows = statement.query_map([], read_raw)?;
            rows.map(|row| TurnView::try_from(row?))
                .collect::<Result<_, _>>()?
        };
        for turn in &unfinished {
            let error = TurnError {
                kind: ErrorKind::HostStopped,
                stage: stage_of(turn.status),
                detail: "the host stopped before this reply finished".into(),
            };
            let outcome = Outcome {
                status: TurnStatus::Failed,
                reply: &turn.reply_text,
                error: Some(&error),
                usage: None,
            };
            let step = StepDetail::Failed {
                error: error.clone(),
                response: None,
                reasoning: String::new(),
            };
            self.finish_turn(&turn.id, &outcome, step)?;
        }
        Ok(unfinished.len())
    }
}

/// Where a turn with this status was when it broke off.
pub(crate) fn stage_of(status: TurnStatus) -> Stage {
    match status {
        TurnStatus::Queued => Stage::Queue,
        TurnStatus::BuildingContext => Stage::Context,
        TurnStatus::CallingModel => Stage::Model,
        _ => Stage::Stream,
    }
}

#[cfg(test)]
mod tests {
    use super::title_from;

    #[test]
    fn titles_are_one_short_line() {
        assert_eq!(title_from("  明天\n提醒我 "), "明天 提醒我");
        let long = title_from(&"字".repeat(40));
        assert_eq!(long.chars().count(), 29);
        assert!(long.ends_with('…'));
    }
}
