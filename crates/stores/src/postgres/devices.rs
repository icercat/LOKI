use loki_core::{
    StoreError, new_id, now_ms,
    store::{hash_token, new_token},
};
use loki_protocol::Device;

use super::{Postgres, clean};
use crate::error::Fail;

impl Postgres {
    pub(super) async fn add_device(&self, name: &str) -> Result<(Device, String), Fail> {
        let token = new_token();
        let device = Device {
            id: new_id(),
            name: clean(name).into_owned(),
            created_at: now_ms(),
            last_seen_at: None,
            online: false,
        };
        self.client()
            .await?
            .execute(
                "INSERT INTO devices (id, name, token_hash, created_at) VALUES ($1, $2, $3, $4)",
                &[
                    &device.id,
                    &device.name,
                    &hash_token(&token),
                    &device.created_at,
                ],
            )
            .await?;
        Ok((device, token))
    }

    pub(super) async fn devices(&self) -> Result<Vec<Device>, Fail> {
        self.client()
            .await?
            .query(
                "SELECT id, name, created_at, last_seen_at FROM devices
                 WHERE revoked_at IS NULL ORDER BY id",
                &[],
            )
            .await?
            .iter()
            .map(|row| {
                Ok(Device {
                    id: row.try_get(0)?,
                    name: row.try_get(1)?,
                    created_at: row.try_get(2)?,
                    last_seen_at: row.try_get(3)?,
                    online: false,
                })
            })
            .collect()
    }

    pub(super) async fn authenticate(&self, token: &str) -> Result<Option<Device>, Fail> {
        let now = now_ms();
        self.client()
            .await?
            .query_opt(
                "UPDATE devices SET last_seen_at = $1
                 WHERE token_hash = $2 AND revoked_at IS NULL
                 RETURNING id, name, created_at",
                &[&now, &hash_token(token)],
            )
            .await?
            .map(|row| {
                Ok(Device {
                    id: row.try_get(0)?,
                    name: row.try_get(1)?,
                    created_at: row.try_get(2)?,
                    last_seen_at: Some(now),
                    online: true,
                })
            })
            .transpose()
    }

    pub(super) async fn device_is_active(&self, id: &str) -> Result<bool, Fail> {
        Ok(self
            .client()
            .await?
            .query_one(
                "SELECT EXISTS (SELECT 1 FROM devices WHERE id = $1 AND revoked_at IS NULL)",
                &[&id],
            )
            .await?
            .try_get(0)?)
    }

    pub(super) async fn revoke_device(&self, id: &str) -> Result<(), Fail> {
        match self
            .client()
            .await?
            .execute(
                "UPDATE devices SET revoked_at = $1 WHERE id = $2 AND revoked_at IS NULL",
                &[&now_ms(), &id],
            )
            .await?
        {
            0 => Err(StoreError::NotFound.into()),
            _ => Ok(()),
        }
    }
}
