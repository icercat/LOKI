use loki_protocol::Device;
use rusqlite::{OptionalExtension, params};
use sha2::{Digest, Sha256};

use super::{Store, StoreError};
use crate::{new_id, now_ms};

fn hash(token: &str) -> String {
    hex::encode(Sha256::digest(token.as_bytes()))
}

/// 256 random bits. High entropy, so a plain hash is enough at rest.
pub fn new_token() -> String {
    let mut bytes = [0_u8; 32];
    getrandom::fill(&mut bytes).expect("the operating system provides randomness");
    format!("loki_{}", hex::encode(bytes))
}

impl Store {
    /// Returns the device and its token. The token is not stored.
    pub fn add_device(&self, name: &str) -> Result<(Device, String), StoreError> {
        let token = new_token();
        let device = Device {
            id: new_id(),
            name: name.to_owned(),
            created_at: now_ms(),
            last_seen_at: None,
            online: false,
        };
        self.lock().execute(
            "INSERT INTO devices (id, name, token_hash, created_at) VALUES (?, ?, ?, ?)",
            params![device.id, device.name, hash(&token), device.created_at],
        )?;
        Ok((device, token))
    }

    pub fn devices(&self) -> Result<Vec<Device>, StoreError> {
        let connection = self.lock();
        let mut statement = connection.prepare_cached(
            "SELECT id, name, created_at, last_seen_at FROM devices
             WHERE revoked_at IS NULL ORDER BY id",
        )?;
        let rows = statement.query_map([], |row| {
            Ok(Device {
                id: row.get(0)?,
                name: row.get(1)?,
                created_at: row.get(2)?,
                last_seen_at: row.get(3)?,
                online: false,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// The device this token belongs to, unless it was revoked.
    pub fn authenticate(&self, token: &str) -> Result<Option<Device>, StoreError> {
        let connection = self.lock();
        let now = now_ms();
        Ok(connection
            .query_row(
                "UPDATE devices SET last_seen_at = ?
                 WHERE token_hash = ? AND revoked_at IS NULL
                 RETURNING id, name, created_at",
                params![now, hash(token)],
                |row| {
                    Ok(Device {
                        id: row.get(0)?,
                        name: row.get(1)?,
                        created_at: row.get(2)?,
                        last_seen_at: Some(now),
                        online: true,
                    })
                },
            )
            .optional()?)
    }

    pub fn device_is_active(&self, id: &str) -> Result<bool, StoreError> {
        Ok(self.lock().query_row(
            "SELECT EXISTS (SELECT 1 FROM devices WHERE id = ? AND revoked_at IS NULL)",
            [id],
            |row| row.get(0),
        )?)
    }

    pub fn revoke_device(&self, id: &str) -> Result<(), StoreError> {
        match self.lock().execute(
            "UPDATE devices SET revoked_at = ? WHERE id = ? AND revoked_at IS NULL",
            params![now_ms(), id],
        )? {
            0 => Err(StoreError::NotFound),
            _ => Ok(()),
        }
    }
}
