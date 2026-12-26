use deadpool_postgres::{GenericClient, Transaction};
use loki_core::{
    StoreError, new_id, now_ms,
    slots::{Role, StoredMessage},
    store::{Accepted, NewTurn, Outcome, title_from},
};
use loki_protocol::{StepDetail, TraceStep, TurnStatus, TurnView};
use tokio_postgres::Row;

use super::{Postgres, clean};
use crate::error::{Fail, RawTurn};

pub(super) const SELECT_TURN: &str =
    "SELECT t.id, t.conversation_id, t.position, t.attempt, t.status,
        u.content, coalesce(a.content, ''), t.device, t.error, t.usage, t.created_at, t.finished_at
    FROM turns t
    JOIN messages u ON u.conversation_id = t.conversation_id
        AND u.position = t.position AND u.role = 'user'
    LEFT JOIN messages a ON a.turn_id = t.id AND a.role = 'assistant'";

pub(super) fn small(row: &Row, index: usize) -> Result<u32, Fail> {
    let value: i64 = row.try_get(index)?;
    Ok(u32::try_from(value).map_err(|_| StoreError::Corrupt(format!("number {value}")))?)
}

pub(super) fn read(row: &Row) -> Result<TurnView, Fail> {
    RawTurn {
        status: row.try_get(4)?,
        error: row.try_get(8)?,
        usage: row.try_get(9)?,
        view: TurnView {
            id: row.try_get(0)?,
            conversation_id: row.try_get(1)?,
            position: small(row, 2)?,
            attempt: small(row, 3)?,
            status: TurnStatus::Queued,
            user_text: row.try_get(5)?,
            reply_text: row.try_get(6)?,
            device: row.try_get(7)?,
            error: None,
            usage: None,
            pending: None,
            created_at: row.try_get(10)?,
            finished_at: row.try_get(11)?,
        },
    }
    .try_into()
}

async fn find_turn(client: &impl GenericClient, id: &str) -> Result<Option<TurnView>, Fail> {
    let statement = client
        .prepare_cached(&format!("{SELECT_TURN} WHERE t.id = $1"))
        .await?;
    client
        .query_opt(&statement, &[&id])
        .await?
        .as_ref()
        .map(read)
        .transpose()
}

/// Several connections may add to one conversation, so whoever accepts a turn
/// holds the conversation's row until it is saved.
async fn lock_conversation(transaction: &Transaction<'_>, id: &str) -> Result<bool, Fail> {
    Ok(transaction
        .query_opt(
            "SELECT 1 FROM conversations WHERE id = $1 FOR UPDATE",
            &[&id],
        )
        .await?
        .is_some())
}

async fn insert_step(
    client: &impl GenericClient,
    turn_id: &str,
    created_at: i64,
    detail: StepDetail,
) -> Result<TraceStep, Fail> {
    let elapsed_ms = (now_ms() - created_at).max(0);
    let statement = client
        .prepare_cached(
            "INSERT INTO trace_steps (turn_id, seq, elapsed_ms, payload)
             SELECT $1::text, coalesce(max(seq) + 1, 0), $2::bigint, $3::text
             FROM trace_steps WHERE turn_id = $1
             RETURNING seq",
        )
        .await?;
    let row = client
        .query_one(
            &statement,
            &[&turn_id, &elapsed_ms, &serde_json::to_string(&detail)?],
        )
        .await?;
    Ok(TraceStep {
        turn_id: turn_id.to_owned(),
        seq: small(&row, 0)?,
        elapsed_ms,
        detail,
    })
}

async fn save_reply(
    client: &impl GenericClient,
    turn_id: &str,
    text: &str,
    complete: bool,
) -> Result<(), Fail> {
    let statement = client
        .prepare_cached(
            "INSERT INTO messages (id, conversation_id, turn_id, position, role, content, complete, created_at)
             SELECT $1::text, conversation_id, id, position, 'assistant', $2::text, $3::boolean, $4::bigint
             FROM turns WHERE id = $5
             ON CONFLICT (turn_id, role) DO UPDATE SET content = excluded.content, complete = excluded.complete",
        )
        .await?;
    client
        .execute(
            &statement,
            &[&new_id(), &clean(text), &complete, &now_ms(), &turn_id],
        )
        .await?;
    Ok(())
}

async fn finish_accept(
    transaction: Transaction<'_>,
    turn_id: &str,
    device: &str,
    now: i64,
) -> Result<Accepted, Fail> {
    let received = StepDetail::Received {
        device: device.to_owned(),
    };
    insert_step(&transaction, turn_id, now, received).await?;
    let turn = find_turn(&transaction, turn_id)
        .await?
        .ok_or(StoreError::NotFound)?;
    transaction.commit().await?;
    Ok(Accepted { turn, is_new: true })
}

impl Postgres {
    pub(super) async fn append_remark(
        &self,
        id: &str,
        device: &str,
        line: &str,
    ) -> Result<Accepted, Fail> {
        let mut client = self.client().await?;
        let tx = client.transaction().await?;
        if let Some(turn) = find_turn(&tx, id).await? {
            return Ok(Accepted {
                turn,
                is_new: false,
            });
        }
        let now = now_ms();
        let thread: String = match tx
            .query_opt(
                "SELECT id FROM conversations WHERE id LIKE 'remarks-%' LIMIT 1 FOR UPDATE",
                &[],
            )
            .await?
        {
            Some(row) => row.try_get(0)?,
            None => format!("remarks-{}", new_id()),
        };
        tx.execute(
            "INSERT INTO conversations (id, title, created_at, updated_at) VALUES ($1, '主動搭話', $2, $2)
             ON CONFLICT (id) DO UPDATE SET updated_at = excluded.updated_at",
            &[&thread, &now],
        ).await?;
        tx.execute(
            "INSERT INTO turns (id, conversation_id, position, attempt, device, status, created_at, finished_at)
             SELECT $1::text, $2::text, coalesce(max(position) + 1, 0), 1, $3::text, 'completed', $4::bigint, $4::bigint
             FROM turns WHERE conversation_id = $2",
            &[&id, &thread, &clean(device), &now],
        ).await?;
        tx.execute(
            "INSERT INTO messages (id, conversation_id, turn_id, position, role, content, complete, created_at)
             SELECT $1::text, conversation_id, id, position, 'user', '', true, $2::bigint FROM turns WHERE id = $3",
            &[&new_id(), &now, &id],
        ).await?;
        save_reply(&tx, id, line, true).await?;
        let turn = find_turn(&tx, id).await?.ok_or(StoreError::NotFound)?;
        tx.commit().await?;
        Ok(Accepted { turn, is_new: true })
    }

    pub(super) async fn accept_turn(&self, new: &NewTurn<'_>) -> Result<Accepted, Fail> {
        let mut client = self.client().await?;
        let transaction = client.transaction().await?;
        let exists = lock_conversation(&transaction, new.conversation_id).await?;
        if let Some(turn) = find_turn(&transaction, new.turn_id).await? {
            return Ok(Accepted {
                turn,
                is_new: false,
            });
        }
        if !exists {
            return Err(StoreError::NotFound.into());
        }
        let now = now_ms();
        let text = clean(new.text);
        let device = clean(new.device);
        transaction
            .execute(
                "UPDATE conversations
                 SET updated_at = $1, title = CASE title WHEN '' THEN $2 ELSE title END
                 WHERE id = $3",
                &[&now, &title_from(&text), &new.conversation_id],
            )
            .await?;
        transaction
            .execute(
                "INSERT INTO turns (id, conversation_id, position, attempt, device, status, created_at)
                 SELECT $1::text, $2::text, coalesce(max(position) + 1, 0), 1, $3::text, 'queued', $4::bigint
                 FROM turns WHERE conversation_id = $2",
                &[&new.turn_id, &new.conversation_id, &device, &now],
            )
            .await?;
        transaction
            .execute(
                "INSERT INTO messages (id, conversation_id, turn_id, position, role, content, complete, created_at)
                 SELECT $1::text, conversation_id, id, position, 'user', $2::text, TRUE, $3::bigint
                 FROM turns WHERE id = $4",
                &[&new_id(), &text, &now, &new.turn_id],
            )
            .await?;
        finish_accept(transaction, new.turn_id, &device, now).await
    }

    pub(super) async fn accept_retry(
        &self,
        turn_id: &str,
        retry_of: &str,
        device: &str,
    ) -> Result<Accepted, Fail> {
        let mut client = self.client().await?;
        let transaction = client.transaction().await?;
        // A turn never changes conversation, so this read may come before the lock.
        if let Some(turn) = find_turn(&transaction, retry_of).await? {
            lock_conversation(&transaction, &turn.conversation_id).await?;
        }
        if let Some(turn) = find_turn(&transaction, turn_id).await? {
            return Ok(Accepted {
                turn,
                is_new: false,
            });
        }
        let previous = find_turn(&transaction, retry_of)
            .await?
            .ok_or(StoreError::NotFound)?;
        let (position, attempt) = (i64::from(previous.position), i64::from(previous.attempt));
        let is_latest: bool = transaction
            .query_one(
                "SELECT NOT EXISTS (SELECT 1 FROM turns
                    WHERE conversation_id = $1 AND (position, attempt) > ($2, $3))",
                &[&previous.conversation_id, &position, &attempt],
            )
            .await?
            .try_get(0)?;
        if !is_latest || !matches!(previous.status, TurnStatus::Failed | TurnStatus::Cancelled) {
            return Err(StoreError::NotRetryable.into());
        }
        let now = now_ms();
        let device = clean(device);
        transaction
            .execute(
                "INSERT INTO turns (id, conversation_id, position, attempt, retry_of, device, status, created_at)
                 VALUES ($1, $2, $3, $4, $5, $6, 'queued', $7)",
                &[
                    &turn_id,
                    &previous.conversation_id,
                    &position,
                    &(attempt + 1),
                    &retry_of,
                    &device,
                    &now,
                ],
            )
            .await?;
        transaction
            .execute(
                "UPDATE conversations SET updated_at = $1 WHERE id = $2",
                &[&now, &previous.conversation_id],
            )
            .await?;
        finish_accept(transaction, turn_id, &device, now).await
    }

    pub(super) async fn turn(&self, id: &str) -> Result<TurnView, Fail> {
        let client = self.client().await?;
        Ok(find_turn(&client, id).await?.ok_or(StoreError::NotFound)?)
    }

    pub(super) async fn turns(&self, conversation_id: &str) -> Result<Vec<TurnView>, Fail> {
        self.client()
            .await?
            .query(
                &format!(
                    "{SELECT_TURN} WHERE t.conversation_id = $1 ORDER BY t.position, t.attempt"
                ),
                &[&conversation_id],
            )
            .await?
            .iter()
            .map(read)
            .collect()
    }

    pub(super) async fn next_queued(
        &self,
        conversation_id: &str,
    ) -> Result<Option<TurnView>, Fail> {
        self.client()
            .await?
            .query_opt(
                &format!(
                    "{SELECT_TURN} WHERE t.status = 'queued' AND t.conversation_id = $1
                     ORDER BY t.position, t.attempt LIMIT 1"
                ),
                &[&conversation_id],
            )
            .await?
            .as_ref()
            .map(read)
            .transpose()
    }

    pub(super) async fn unfinished(&self) -> Result<Vec<TurnView>, Fail> {
        self.client()
            .await?
            .query(
                &format!(
                    "{SELECT_TURN} WHERE t.status NOT IN ('completed', 'failed', 'cancelled')"
                ),
                &[],
            )
            .await?
            .iter()
            .map(read)
            .collect()
    }

    pub(super) async fn set_status(&self, turn_id: &str, status: TurnStatus) -> Result<(), Fail> {
        self.client()
            .await?
            .execute(
                "UPDATE turns SET status = $1 WHERE id = $2",
                &[&status.as_str(), &turn_id],
            )
            .await?;
        Ok(())
    }

    pub(super) async fn save_partial(&self, turn_id: &str, text: &str) -> Result<(), Fail> {
        let client = self.client().await?;
        save_reply(&client, turn_id, text, false).await
    }

    pub(super) async fn finish_turn(
        &self,
        turn_id: &str,
        outcome: &Outcome<'_>,
        last_step: StepDetail,
    ) -> Result<(TurnView, TraceStep), Fail> {
        let mut client = self.client().await?;
        let transaction = client.transaction().await?;
        let error = outcome.error.map(serde_json::to_string).transpose()?;
        let usage = outcome
            .usage
            .map(|usage| serde_json::to_string(&usage))
            .transpose()?;
        transaction
            .execute(
                "UPDATE turns SET status = $1, error = $2, usage = $3, finished_at = $4
                 WHERE id = $5",
                &[
                    &outcome.status.as_str(),
                    &error,
                    &usage,
                    &now_ms(),
                    &turn_id,
                ],
            )
            .await?;
        if !outcome.reply.is_empty() {
            let complete = outcome.status == TurnStatus::Completed;
            save_reply(&transaction, turn_id, outcome.reply, complete).await?;
        }
        let turn = find_turn(&transaction, turn_id)
            .await?
            .ok_or(StoreError::NotFound)?;
        let step = insert_step(&transaction, turn_id, turn.created_at, last_step).await?;
        transaction.commit().await?;
        Ok((turn, step))
    }

    pub(super) async fn add_step(
        &self,
        turn: &TurnView,
        detail: StepDetail,
    ) -> Result<TraceStep, Fail> {
        let client = self.client().await?;
        insert_step(&client, &turn.id, turn.created_at, detail).await
    }

    pub(super) async fn trace(&self, turn_id: &str) -> Result<Vec<TraceStep>, Fail> {
        self.client()
            .await?
            .query(
                "SELECT seq, elapsed_ms, payload FROM trace_steps WHERE turn_id = $1 ORDER BY seq",
                &[&turn_id],
            )
            .await?
            .iter()
            .map(|row| {
                Ok(TraceStep {
                    turn_id: turn_id.to_owned(),
                    seq: small(row, 0)?,
                    elapsed_ms: row.try_get(1)?,
                    detail: serde_json::from_str(row.try_get(2)?)?,
                })
            })
            .collect()
    }

    pub(super) async fn history_before(
        &self,
        conversation_id: &str,
        position: u32,
    ) -> Result<Vec<StoredMessage>, Fail> {
        self.client()
            .await?
            .query(
                "SELECT id, role, content, position FROM messages
                 WHERE conversation_id = $1 AND position < $2 AND complete
                 ORDER BY position, role = 'assistant'",
                &[&conversation_id, &i64::from(position)],
            )
            .await?
            .iter()
            .map(|row| {
                Ok(StoredMessage {
                    id: row.try_get(0)?,
                    role: match row.try_get(1)? {
                        "user" => Role::User,
                        _ => Role::Assistant,
                    },
                    content: row.try_get(2)?,
                    position: small(row, 3)?,
                })
            })
            .collect()
    }
}
