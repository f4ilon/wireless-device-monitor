//! SQLite implementation of [`IdentityStore`].

use rusqlite::Connection;

use crate::core::{
    connection::ConnectionState,
    device::DeviceId,
    identity::{DeviceProfile, HardwareKey, IdentityError, IdentityStore},
};

use super::{
    StorageError,
    repository::{self, BatteryCapability, NewAlias, NewDevice},
};

/// Identity store backed by the application database.
pub struct SqliteIdentityStore<'a> {
    connection: &'a Connection,
}

impl<'a> SqliteIdentityStore<'a> {
    #[must_use]
    pub fn new(connection: &'a Connection) -> Self {
        Self { connection }
    }
}

impl IdentityStore for SqliteIdentityStore<'_> {
    fn lookup(&self, keys: &[HardwareKey]) -> Result<Vec<DeviceId>, IdentityError> {
        let mut matches: Vec<(i64, DeviceId)> = Vec::new();
        for key in keys {
            let found = repository::find_device_and_age_by_alias(
                self.connection,
                key.key_type(),
                &key.key_value(),
            )
            .map_err(identity_error)?;
            if let Some((device_id, first_seen_at)) = found {
                matches.push((first_seen_at, device_id));
            }
        }

        matches.sort_by(|left, right| {
            left.0
                .cmp(&right.0)
                .then_with(|| left.1.as_str().cmp(right.1.as_str()))
        });
        matches.dedup_by(|left, right| left.1 == right.1);
        Ok(matches
            .into_iter()
            .map(|(_, device_id)| device_id)
            .collect())
    }

    fn create(&mut self, profile: &DeviceProfile) -> Result<DeviceId, IdentityError> {
        let now = repository::unix_millis_now();
        let device = NewDevice {
            canonical_name: profile.canonical_name.clone(),
            custom_name: None,
            vendor: profile.vendor.clone(),
            model: profile.model.clone(),
            category: profile.category,
            parent_receiver_id: None,
            active_transport: profile.transport,
            battery_capability: BatteryCapability::Unknown,
            connection: ConnectionState::Unknown,
            first_seen_at: now,
            last_seen_at: now,
        };
        repository::insert_device(self.connection, &device).map_err(identity_error)
    }

    fn attach(
        &mut self,
        device: &DeviceId,
        keys: &[HardwareKey],
        profile: &DeviceProfile,
    ) -> Result<(), IdentityError> {
        let now = repository::unix_millis_now();
        for key in keys {
            let alias = NewAlias::from_key(device, key, &profile.provider, profile.transport, now);
            repository::upsert_alias(self.connection, &alias).map_err(identity_error)?;
        }
        Ok(())
    }

    fn merge(&mut self, from: &DeviceId, into: &DeviceId) -> Result<(), IdentityError> {
        repository::merge_devices(self.connection, from, into).map_err(identity_error)
    }
}

fn identity_error(error: StorageError) -> IdentityError {
    IdentityError::Store(error.to_string())
}
