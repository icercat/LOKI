use loki_protocol::Device;
use rusqlite::{OptionalExtension, params};

use super::Sqlite;
use crate::error::Fail;
use loki_core::{
    StoreError, new_id, now_ms,
    store::{hash_token, new_token},
};

impl Sqlite {
    pub(super) fn add_device(&self, name: &str) -> Result<(Device, String), Fail> {
        let token = new_token();
        let device = Device {
            id: new_id(),
            name: name.to_owned(),
            created_at: now_ms(),
            last_seen_at: None,
            online: false,
        };
        self.identities().execute(
            "INSERT INTO devices (id, name, token_hash, created_at) VALUES (?, ?, ?, ?)",
            params![
                device.id,
                device.name,
                hash_token(&token),
                device.created_at
            ],
        )?;
        Ok((device, token))
    }

    pub(super) fn devices(&self) -> Result<Vec<Device>, Fail> {
        let connection = self.identities();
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

    pub(super) fn authenticate(&self, token: &str) -> Result<Option<Device>, Fail> {
        let connection = self.identities();
        let now = now_ms();
        Ok(connection
            .query_row(
                "UPDATE devices SET last_seen_at = ?
                 WHERE token_hash = ? AND revoked_at IS NULL
                 RETURNING id, name, created_at",
                params![now, hash_token(token)],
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

    pub(super) fn device_is_active(&self, id: &str) -> Result<bool, Fail> {
        Ok(self.identities().query_row(
            "SELECT EXISTS (SELECT 1 FROM devices WHERE id = ? AND revoked_at IS NULL)",
            [id],
            |row| row.get(0),
        )?)
    }

    pub(super) fn revoke_device(&self, id: &str) -> Result<(), Fail> {
        match self.identities().execute(
            "UPDATE devices SET revoked_at = ? WHERE id = ? AND revoked_at IS NULL",
            params![now_ms(), id],
        )? {
            0 => Err(StoreError::NotFound.into()),
            _ => Ok(()),
        }
    }
}
