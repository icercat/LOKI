use deadpool_postgres::Transaction;
use loki_core::{StoreError, new_id, now_ms, store::Knowledge};

use super::Postgres;
use crate::error::Fail;

async fn insert(
    tx: &Transaction<'_>,
    source: &str,
    texts: &[String],
    at: i64,
) -> Result<usize, Fail> {
    if texts.is_empty() {
        return Ok(0);
    }
    let ids: Vec<_> = texts.iter().map(|_| new_id()).collect();
    let added = tx
        .execute(
            "INSERT INTO knowledge (id, text, source, created_at, text_hash)
         SELECT id, note, $3::text, $4::bigint, sha256(convert_to(note, 'UTF8'))
         FROM unnest($1::text[], $2::text[]) AS incoming(id, note)
         ORDER BY note COLLATE \"C\", id
         ON CONFLICT (text_hash) DO NOTHING",
            &[&ids, &texts, &source, &at],
        )
        .await? as usize;
    // A conflict alone is not proof that the text exists. Recheck the full
    // text in a fresh snapshot and hold the matching rows through commit.
    if added < texts.len()
        && tx
            .query_opt(
                "SELECT 1 FROM unnest($1::text[]) AS incoming(note)
         WHERE NOT EXISTS (
             SELECT 1 FROM knowledge k
             WHERE k.text_hash = sha256(convert_to(note, 'UTF8')) AND k.text = note
             FOR SHARE
         ) LIMIT 1",
                &[&texts],
            )
            .await?
            .is_some()
    {
        return Err(StoreError::Corrupt("knowledge text was not confirmed".into()).into());
    }
    Ok(added)
}

/// Only ids locked by the caller can be retired. A merged fact must not take
/// its originals with it. The other foreign keys retire the related dream links.
async fn retire(tx: &Transaction<'_>, ids: &[String]) -> Result<(), Fail> {
    if ids.is_empty() {
        return Ok(());
    }
    tx.execute(
        "UPDATE memories SET replaced_by = NULL WHERE replaced_by = ANY($1)",
        &[&ids],
    )
    .await?;
    let removed = tx.execute(
        "DELETE FROM memories m WHERE m.id = ANY($1) AND m.turn_id IS NULL AND m.replaced_by IS NULL
         AND EXISTS (SELECT 1 FROM knowledge k
                     WHERE k.text_hash = sha256(convert_to(m.text, 'UTF8')) AND k.text = m.text)",
        &[&ids],
    ).await?;
    if removed as usize != ids.len() {
        return Err(StoreError::Corrupt("knowledge transfer was not confirmed".into()).into());
    }
    Ok(())
}

impl Postgres {
    pub(super) async fn knowledge(&self) -> Result<Vec<Knowledge>, Fail> {
        self.client()
            .await?
            .query(
                "SELECT id, text, source, created_at FROM knowledge ORDER BY created_at, id",
                &[],
            )
            .await?
            .iter()
            .map(|row| {
                Ok(Knowledge {
                    id: row.try_get(0)?,
                    text: row.try_get(1)?,
                    source: row.try_get(2)?,
                    created_at: row.try_get(3)?,
                })
            })
            .collect()
    }

    pub(super) async fn add_knowledge(
        &self,
        source: &str,
        texts: &[String],
    ) -> Result<usize, Fail> {
        let mut client = self.client().await?;
        let tx = client.transaction().await?;
        let added = insert(&tx, source, texts, now_ms()).await?;
        tx.commit().await?;
        Ok(added)
    }

    pub(super) async fn remove_knowledge(&self, id: &str) -> Result<bool, Fail> {
        Ok(self
            .client()
            .await?
            .execute("DELETE FROM knowledge WHERE id = $1", &[&id])
            .await?
            == 1)
    }

    pub(super) async fn move_to_knowledge(
        &self,
        memory_id: &str,
        source: &str,
    ) -> Result<bool, Fail> {
        let mut client = self.client().await?;
        let tx = client.transaction().await?;
        let Some(row) = tx
            .query_opt(
                "SELECT text, created_at FROM memories
             WHERE id = $1 AND turn_id IS NULL AND replaced_by IS NULL FOR UPDATE",
                &[&memory_id],
            )
            .await?
        else {
            return Ok(false);
        };
        insert(&tx, source, &[row.try_get(0)?], row.try_get(1)?).await?;
        retire(&tx, &[memory_id.to_owned()]).await?;
        tx.commit().await?;
        Ok(true)
    }

    pub(super) async fn seed_knowledge(
        &self,
        groups: &[(String, Vec<String>)],
    ) -> Result<(), Fail> {
        let mut client = self.client().await?;
        let tx = client.transaction().await?;
        if tx
            .execute(
                "INSERT INTO knowledge_seeds (name) VALUES ('game_notes') ON CONFLICT DO NOTHING",
                &[],
            )
            .await?
            == 0
        {
            return Ok(());
        }
        // Lock facts before knowledge, in the same order as a manual move.
        let notes: Vec<_> = groups.iter().flat_map(|(_, texts)| texts.iter()).collect();
        let ids = tx
            .query(
                "SELECT id FROM memories WHERE turn_id IS NULL AND replaced_by IS NULL
             AND text COLLATE \"C\" = ANY($1::text[]) ORDER BY id FOR UPDATE",
                &[&notes],
            )
            .await?
            .iter()
            .map(|row| row.try_get(0))
            .collect::<Result<Vec<String>, _>>()?;
        let at = now_ms();
        for (source, texts) in groups {
            insert(&tx, source, texts, at).await?;
        }
        retire(&tx, &ids).await?;
        Ok(tx.commit().await?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::postgres::{MIGRATIONS, tls};

    #[tokio::test]
    async fn v3_upgrade_preserves_the_original_fact_until_the_first_seed() {
        let Ok(url) = std::env::var("LOKI_TEST_DATABASE_URL") else {
            return;
        };
        let schema = format!("test_{}", new_id().replace('-', ""));
        let (mut client, connection) = tokio_postgres::connect(&url, tls().unwrap()).await.unwrap();
        tokio::spawn(async move { connection.await.unwrap() });
        let tx = client.transaction().await.unwrap();
        tx.batch_execute(&format!(
            "CREATE SCHEMA {schema};
             SET LOCAL search_path = {schema};
             CREATE TABLE loki_version (version BIGINT NOT NULL);
             INSERT INTO loki_version VALUES (3)"
        ))
        .await
        .unwrap();
        for sql in &MIGRATIONS[..3] {
            tx.batch_execute(sql).await.unwrap();
        }
        tx.batch_execute(
            "INSERT INTO memories (id, text, created_at) VALUES ('game', 'map', 1), ('user', 'mine', 2)",
        ).await.unwrap();
        tx.commit().await.unwrap();
        let db = Postgres::connect(&url, &schema).await.unwrap();
        assert!(db.knowledge().await.unwrap().is_empty());
        assert_eq!(db.memories().await.unwrap().len(), 2);
        db.seed_knowledge(&[("game".into(), vec!["map".into()])])
            .await
            .unwrap();
        assert_eq!(db.knowledge().await.unwrap()[0].text, "map");
        let remaining = db.memories().await.unwrap();
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0].id, "user");
    }
}
