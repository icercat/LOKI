use loki_core::{StoreError, new_id, now_ms, store::Knowledge};
use rusqlite::{OptionalExtension, Transaction, TransactionBehavior, params};

use super::Sqlite;
use crate::error::Fail;

fn insert(tx: &Transaction<'_>, source: &str, texts: &[String], at: i64) -> Result<usize, Fail> {
    let mut write = tx.prepare_cached(
        "INSERT INTO knowledge (id, text, source, created_at) VALUES (?, ?, ?, ?)
         ON CONFLICT (text) DO NOTHING",
    )?;
    let mut added = 0;
    for text in texts {
        added += write.execute(params![new_id(), text, source, at])?;
    }
    Ok(added)
}

/// A merged fact owns its originals through ON DELETE CASCADE. Free them first,
/// leaving the cascades on dream_changes and kept_apart to clean up this id.
fn retire(tx: &Transaction<'_>, id: &str) -> Result<(), Fail> {
    tx.prepare_cached("UPDATE memories SET replaced_by = NULL WHERE replaced_by = ?")?
        .execute([id])?;
    let removed = tx
        .prepare_cached(
            "DELETE FROM memories WHERE id = ? AND turn_id IS NULL AND replaced_by IS NULL
         AND EXISTS (SELECT 1 FROM knowledge WHERE knowledge.text = memories.text)",
        )?
        .execute([id])?;
    if removed != 1 {
        return Err(StoreError::Corrupt("knowledge transfer was not confirmed".into()).into());
    }
    Ok(())
}

impl Sqlite {
    pub(super) fn knowledge(&self) -> Result<Vec<Knowledge>, Fail> {
        let connection = self.lock();
        let mut statement = connection.prepare(
            "SELECT id, text, source, created_at FROM knowledge ORDER BY created_at, id",
        )?;
        let rows = statement.query_map([], |row| {
            Ok(Knowledge {
                id: row.get(0)?,
                text: row.get(1)?,
                source: row.get(2)?,
                created_at: row.get(3)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub(super) fn add_knowledge(&self, source: &str, texts: &[String]) -> Result<usize, Fail> {
        let mut connection = self.lock();
        let tx = connection.transaction()?;
        let added = insert(&tx, source, texts, now_ms())?;
        tx.commit()?;
        Ok(added)
    }

    pub(super) fn remove_knowledge(&self, id: &str) -> Result<bool, Fail> {
        Ok(self
            .lock()
            .execute("DELETE FROM knowledge WHERE id = ?", [id])?
            == 1)
    }

    pub(super) fn move_to_knowledge(&self, memory_id: &str, source: &str) -> Result<bool, Fail> {
        let mut connection = self.lock();
        let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let fact: Option<(String, i64)> = tx
            .query_row(
                "SELECT text, created_at FROM memories
             WHERE id = ? AND turn_id IS NULL AND replaced_by IS NULL",
                [memory_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        let Some((text, at)) = fact else {
            return Ok(false);
        };
        insert(&tx, source, &[text], at)?;
        retire(&tx, memory_id)?;
        tx.commit()?;
        Ok(true)
    }

    pub(super) fn seed_knowledge(&self, groups: &[(String, Vec<String>)]) -> Result<(), Fail> {
        let mut connection = self.lock();
        let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        if tx.execute(
            "INSERT INTO knowledge_seeds (name) VALUES ('game_notes') ON CONFLICT DO NOTHING",
            [],
        )? == 0
        {
            return Ok(());
        }
        let at = now_ms();
        let mut notes: Vec<&String> = Vec::new();
        for (source, texts) in groups {
            insert(&tx, source, texts, at)?;
            notes.extend(texts);
        }
        // Filter by this bundle, never by all knowledge already in the database.
        let ids = {
            let mut statement = tx.prepare(
                "SELECT id FROM memories WHERE turn_id IS NULL AND replaced_by IS NULL
                 AND text IN (SELECT value FROM json_each(?))",
            )?;
            let rows = statement.query_map([serde_json::to_string(&notes)?], |row| row.get(0))?;
            rows.collect::<rusqlite::Result<Vec<String>>>()?
        };
        for id in ids {
            retire(&tx, &id)?;
        }
        Ok(tx.commit()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sqlite::{MIGRATIONS, version_of};

    #[test]
    fn v3_upgrade_preserves_the_original_fact_until_the_first_seed() {
        let old = rusqlite::Connection::open_in_memory().unwrap();
        for sql in &MIGRATIONS[..3] {
            old.execute_batch(sql).unwrap();
        }
        old.pragma_update(None, "user_version", 3).unwrap();
        old.execute_batch(
            "INSERT INTO memories (id, text, created_at) VALUES ('game', 'map', 1), ('user', 'mine', 2)",
        ).unwrap();
        let db = Sqlite::prepare(old).unwrap();
        assert_eq!(version_of(&db.lock()).unwrap(), MIGRATIONS.len());
        assert!(db.knowledge().unwrap().is_empty());
        assert_eq!(db.memories().unwrap().len(), 2);

        // A failure after insertion must also roll back the durable marker.
        db.lock()
            .execute_batch(
                "CREATE TRIGGER refuse_move BEFORE DELETE ON memories
             BEGIN SELECT RAISE(ABORT, 'failed to retire'); END;",
            )
            .unwrap();
        let groups = [("game".into(), vec!["map".into()])];
        assert!(db.seed_knowledge(&groups).is_err());
        assert!(db.knowledge().unwrap().is_empty());
        assert_eq!(db.memories().unwrap().len(), 2);
        db.lock().execute_batch("DROP TRIGGER refuse_move").unwrap();
        db.seed_knowledge(&groups).unwrap();
        assert_eq!(db.knowledge().unwrap()[0].text, "map");
        let remaining = db.memories().unwrap();
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0].id, "user");
    }
}
