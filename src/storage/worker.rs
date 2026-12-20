//! Dedicated SQLite writer thread with batching and retention.

use std::{
    path::PathBuf,
    sync::mpsc::{self, Receiver, RecvTimeoutError, Sender},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use rusqlite::Connection;
use tracing::{error, info, warn};

use crate::core::{
    connection::ConnectionState,
    device::{DeviceCategory, DeviceId, Transport},
    identity::{DeviceProfile, HardwareKey, IdentityResolver},
};

use super::{
    StorageError,
    identity::SqliteIdentityStore,
    migrations,
    repository::{self, BatteryRow, NewAlias, NewDevice, NotificationStateRow},
};

/// Window used to coalesce burst writes into one transaction.
pub const BATCH_WINDOW: Duration = Duration::from_millis(250);
/// New history point is forced after this interval even when the reading is unchanged.
pub const HISTORY_HEARTBEAT_MS: i64 = 30 * 60 * 1000;

const MAINTENANCE_START_DELAY: Duration = Duration::from_secs(30);
const MAINTENANCE_INTERVAL: Duration = Duration::from_secs(24 * 60 * 60);
const ACK_TIMEOUT: Duration = Duration::from_secs(10);

/// Commands accepted by the storage worker.
#[derive(Debug)]
pub enum StorageCommand {
    UpsertDevice(NewDevice),
    TouchDevice {
        device_id: DeviceId,
        state: ConnectionState,
        now: i64,
    },
    SetCustomName {
        device_id: DeviceId,
        name: Option<String>,
    },
    SetHidden {
        device_id: DeviceId,
        hidden: bool,
    },
    SetLowBatteryThreshold {
        device_id: DeviceId,
        threshold: Option<u8>,
    },
    SetFavorite {
        device_id: DeviceId,
        favorite: bool,
    },
    UpdateDeviceMetadata {
        device_id: DeviceId,
        canonical_name: String,
        vendor: Option<String>,
        model: Option<String>,
        category: DeviceCategory,
        transport: Transport,
    },
    SetParentReceiver {
        device_id: DeviceId,
        parent: Option<DeviceId>,
    },
    UpsertAlias(NewAlias),
    RecordBattery {
        reading: BatteryRow,
    },
    PutNotificationState(NotificationStateRow),
    ResolveIdentity {
        profile: DeviceProfile,
        keys: Vec<HardwareKey>,
        ack: Sender<Result<DeviceId, StorageError>>,
    },
    MergeDevices {
        from: DeviceId,
        into: DeviceId,
        ack: Sender<Result<(), StorageError>>,
    },
    UnmergeAlias {
        alias_id: i64,
        ack: Sender<Result<Option<DeviceId>, StorageError>>,
    },
    MoveAlias {
        alias_id: i64,
        device_id: DeviceId,
        ack: Sender<Result<bool, StorageError>>,
    },
    PurgeHistory {
        older_than: i64,
        ack: Sender<Result<usize, StorageError>>,
    },
    Flush(Sender<()>),
    Shutdown,
}

/// Handle to the writer thread.
pub struct StorageWorker {
    commands: Sender<StorageCommand>,
    thread: Option<JoinHandle<()>>,
}

impl StorageWorker {
    /// Opens the database in a new thread and waits until migrations finish.
    ///
    /// # Errors
    ///
    /// Returns an error when the thread cannot be spawned or the database
    /// cannot be opened and migrated.
    pub fn spawn(path: PathBuf, retention_days: u16) -> Result<Self, StorageError> {
        let (command_tx, command_rx) = mpsc::channel();
        let (init_tx, init_rx) = mpsc::channel();

        let thread = thread::Builder::new()
            .name("wdm-storage".to_owned())
            .spawn(move || {
                let connection = match super::open_connection(&path).and_then(|mut connection| {
                    migrations::run(&mut connection, &path)?;
                    Ok(connection)
                }) {
                    Ok(connection) => connection,
                    Err(error) => {
                        let _ = init_tx.send(Err(error));
                        return;
                    }
                };

                if init_tx.send(Ok(())).is_err() {
                    return;
                }
                run(connection, command_rx, retention_days);
            })?;

        match init_rx.recv_timeout(ACK_TIMEOUT) {
            Ok(Ok(())) => Ok(Self {
                commands: command_tx,
                thread: Some(thread),
            }),
            Ok(Err(error)) => Err(error),
            Err(_) => Err(StorageError::WorkerStopped),
        }
    }

    /// Sends a command without waiting for completion.
    ///
    /// # Errors
    ///
    /// Returns an error when the writer thread has stopped.
    pub fn send(&self, command: StorageCommand) -> Result<(), StorageError> {
        self.commands
            .send(command)
            .map_err(|_| StorageError::WorkerStopped)
    }

    /// Waits until all previously sent commands are committed.
    ///
    /// # Errors
    ///
    /// Returns an error when the writer thread has stopped or does not answer.
    pub fn flush(&self) -> Result<(), StorageError> {
        let (ack_tx, ack_rx) = mpsc::channel();
        self.send(StorageCommand::Flush(ack_tx))?;
        ack_rx
            .recv_timeout(ACK_TIMEOUT)
            .map_err(|_| StorageError::WorkerStopped)
    }

    /// Resolves or creates a logical device for the given hardware keys.
    ///
    /// # Errors
    ///
    /// Returns an error when the writer thread rejects the request.
    pub fn resolve_identity(
        &self,
        profile: &DeviceProfile,
        keys: &[HardwareKey],
    ) -> Result<DeviceId, StorageError> {
        self.request(|ack| StorageCommand::ResolveIdentity {
            profile: profile.clone(),
            keys: keys.to_vec(),
            ack,
        })
    }

    /// Merges one logical device into another.
    ///
    /// # Errors
    ///
    /// Returns an error when the writer thread rejects the request.
    pub fn merge_devices(&self, from: &DeviceId, into: &DeviceId) -> Result<(), StorageError> {
        self.request(|ack| StorageCommand::MergeDevices {
            from: from.clone(),
            into: into.clone(),
            ack,
        })
    }

    /// Splits one alias into a new logical device.
    ///
    /// # Errors
    ///
    /// Returns an error when the writer thread rejects the request.
    pub fn unmerge_alias(&self, alias_id: i64) -> Result<Option<DeviceId>, StorageError> {
        self.request(|ack| StorageCommand::UnmergeAlias { alias_id, ack })
    }

    /// Stores one battery reading with history deduplication.
    ///
    /// # Errors
    ///
    /// Returns an error when the writer thread has stopped.
    pub fn record_battery(&self, reading: BatteryRow) -> Result<(), StorageError> {
        self.send(StorageCommand::RecordBattery { reading })
    }

    /// Updates the canonical device metadata.
    ///
    /// # Errors
    ///
    /// Returns an error when the writer thread has stopped.
    #[allow(clippy::too_many_arguments)]
    pub fn update_device_metadata(
        &self,
        device_id: &DeviceId,
        canonical_name: &str,
        vendor: Option<&str>,
        model: Option<&str>,
        category: DeviceCategory,
        transport: Transport,
    ) -> Result<(), StorageError> {
        self.send(StorageCommand::UpdateDeviceMetadata {
            device_id: device_id.clone(),
            canonical_name: canonical_name.to_owned(),
            vendor: vendor.map(str::to_owned),
            model: model.map(str::to_owned),
            category,
            transport,
        })
    }

    /// Deletes history points older than `older_than`.
    ///
    /// # Errors
    ///
    /// Returns an error when the writer thread rejects the request.
    pub fn purge_history(&self, older_than: i64) -> Result<usize, StorageError> {
        self.request(|ack| StorageCommand::PurgeHistory { older_than, ack })
    }

    /// Stores a user-defined device name; `None` restores the system name.
    ///
    /// # Errors
    ///
    /// Returns an error when the writer thread has stopped.
    pub fn set_custom_name(
        &self,
        device_id: &DeviceId,
        name: Option<&str>,
    ) -> Result<(), StorageError> {
        self.send(StorageCommand::SetCustomName {
            device_id: device_id.clone(),
            name: name.map(str::to_owned),
        })
    }

    /// Hides or shows a device in the main list.
    ///
    /// # Errors
    ///
    /// Returns an error when the writer thread has stopped.
    pub fn set_hidden(&self, device_id: &DeviceId, hidden: bool) -> Result<(), StorageError> {
        self.send(StorageCommand::SetHidden {
            device_id: device_id.clone(),
            hidden,
        })
    }

    /// Stores a per-device low-battery threshold override.
    ///
    /// # Errors
    ///
    /// Returns an error when the writer thread has stopped.
    pub fn set_low_battery_threshold(
        &self,
        device_id: &DeviceId,
        threshold: Option<u8>,
    ) -> Result<(), StorageError> {
        self.send(StorageCommand::SetLowBatteryThreshold {
            device_id: device_id.clone(),
            threshold,
        })
    }

    /// Marks a device as pinned to the tray.
    ///
    /// # Errors
    ///
    /// Returns an error when the writer thread has stopped.
    pub fn set_favorite(&self, device_id: &DeviceId, favorite: bool) -> Result<(), StorageError> {
        self.send(StorageCommand::SetFavorite {
            device_id: device_id.clone(),
            favorite,
        })
    }

    /// Persists one notification hysteresis state.
    ///
    /// # Errors
    ///
    /// Returns an error when the writer thread has stopped.
    pub fn put_notification_state(&self, state: &NotificationStateRow) -> Result<(), StorageError> {
        self.send(StorageCommand::PutNotificationState(state.clone()))
    }

    /// Records the receiver a device is connected through.
    ///
    /// # Errors
    ///
    /// Returns an error when the writer thread has stopped.
    pub fn set_parent_receiver(
        &self,
        device_id: &DeviceId,
        parent: Option<&DeviceId>,
    ) -> Result<(), StorageError> {
        self.send(StorageCommand::SetParentReceiver {
            device_id: device_id.clone(),
            parent: parent.cloned(),
        })
    }

    fn request<T>(
        &self,
        build: impl FnOnce(Sender<Result<T, StorageError>>) -> StorageCommand,
    ) -> Result<T, StorageError> {
        let (ack_tx, ack_rx) = mpsc::channel();
        self.send(build(ack_tx))?;
        ack_rx
            .recv_timeout(ACK_TIMEOUT)
            .map_err(|_| StorageError::WorkerStopped)?
    }
}

impl Drop for StorageWorker {
    fn drop(&mut self) {
        let _ = self.commands.send(StorageCommand::Shutdown);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn run(mut connection: Connection, commands: Receiver<StorageCommand>, retention_days: u16) {
    let mut buffer = Vec::new();
    let mut next_maintenance = Instant::now() + MAINTENANCE_START_DELAY;

    loop {
        match commands.recv_timeout(BATCH_WINDOW) {
            Ok(StorageCommand::Shutdown) => {
                apply_batch(&mut connection, &mut buffer);
                break;
            }
            Ok(StorageCommand::Flush(ack)) => {
                apply_batch(&mut connection, &mut buffer);
                let _ = ack.send(());
            }
            Ok(command) if is_direct(&command) => {
                apply_batch(&mut connection, &mut buffer);
                handle_direct(&mut connection, command);
            }
            Ok(command) => {
                buffer.push(command);
                let mut flush_acks = Vec::new();
                let mut direct = None;
                let mut shutdown = false;
                let deadline = Instant::now() + BATCH_WINDOW;

                loop {
                    let remaining = deadline.saturating_duration_since(Instant::now());
                    if remaining.is_zero() {
                        break;
                    }
                    match commands.recv_timeout(remaining) {
                        Ok(StorageCommand::Shutdown) => {
                            shutdown = true;
                            break;
                        }
                        Ok(StorageCommand::Flush(ack)) => {
                            flush_acks.push(ack);
                            break;
                        }
                        Ok(command) if is_direct(&command) => {
                            direct = Some(command);
                            break;
                        }
                        Ok(command) => buffer.push(command),
                        Err(RecvTimeoutError::Timeout) => break,
                        Err(RecvTimeoutError::Disconnected) => {
                            shutdown = true;
                            break;
                        }
                    }
                }

                apply_batch(&mut connection, &mut buffer);
                for ack in flush_acks {
                    let _ = ack.send(());
                }
                if let Some(command) = direct {
                    handle_direct(&mut connection, command);
                }
                if shutdown {
                    break;
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => {
                apply_batch(&mut connection, &mut buffer);
                break;
            }
        }

        if Instant::now() >= next_maintenance {
            maintenance(&connection, retention_days);
            next_maintenance = Instant::now() + MAINTENANCE_INTERVAL;
        }
    }
}

fn is_direct(command: &StorageCommand) -> bool {
    matches!(
        command,
        StorageCommand::ResolveIdentity { .. }
            | StorageCommand::MergeDevices { .. }
            | StorageCommand::UnmergeAlias { .. }
            | StorageCommand::MoveAlias { .. }
            | StorageCommand::PurgeHistory { .. }
    )
}

fn handle_direct(connection: &mut Connection, command: StorageCommand) {
    match command {
        StorageCommand::ResolveIdentity { profile, keys, ack } => {
            let result = resolve_identity(connection, &profile, &keys);
            let _ = ack.send(result);
        }
        StorageCommand::MergeDevices { from, into, ack } => {
            let result = repository::merge_devices(connection, &from, &into);
            let _ = ack.send(result);
        }
        StorageCommand::UnmergeAlias { alias_id, ack } => {
            let result =
                repository::unmerge_alias(connection, alias_id, repository::unix_millis_now());
            let _ = ack.send(result);
        }
        StorageCommand::MoveAlias {
            alias_id,
            device_id,
            ack,
        } => {
            let result = repository::move_alias(connection, alias_id, &device_id);
            let _ = ack.send(result);
        }
        StorageCommand::PurgeHistory { older_than, ack } => {
            let result = repository::purge_history(connection, older_than);
            let _ = ack.send(result);
        }
        _ => warn!("non-direct storage command reached handle_direct"),
    }
}

fn apply_batch(connection: &mut Connection, buffer: &mut Vec<StorageCommand>) {
    if buffer.is_empty() {
        return;
    }

    let result = (|| -> Result<(), StorageError> {
        let transaction =
            connection.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        for command in buffer.iter() {
            apply_command(&transaction, command)?;
        }
        transaction.commit()?;
        Ok(())
    })();

    buffer.clear();
    if let Err(error) = result {
        error!(%error, "failed to commit a storage batch");
    }
}

fn apply_command(connection: &Connection, command: &StorageCommand) -> Result<(), StorageError> {
    match command {
        StorageCommand::UpsertDevice(device) => {
            repository::insert_device(connection, device)?;
        }
        StorageCommand::TouchDevice {
            device_id,
            state,
            now,
        } => {
            repository::update_device_connection(connection, device_id, *state, *now)?;
        }
        StorageCommand::SetCustomName { device_id, name } => {
            repository::set_custom_name(connection, device_id, name.as_deref())?;
        }
        StorageCommand::SetHidden { device_id, hidden } => {
            repository::set_device_hidden(connection, device_id, *hidden)?;
        }
        StorageCommand::SetLowBatteryThreshold {
            device_id,
            threshold,
        } => {
            repository::set_low_battery_threshold(connection, device_id, *threshold)?;
        }
        StorageCommand::SetFavorite {
            device_id,
            favorite,
        } => {
            repository::set_device_favorite(connection, device_id, *favorite)?;
        }
        StorageCommand::UpdateDeviceMetadata {
            device_id,
            canonical_name,
            vendor,
            model,
            category,
            transport,
        } => {
            repository::update_device_metadata(
                connection,
                device_id,
                canonical_name,
                vendor.as_deref(),
                model.as_deref(),
                *category,
                *transport,
            )?;
        }
        StorageCommand::UpsertAlias(alias) => {
            repository::upsert_alias(connection, alias)?;
        }
        StorageCommand::SetParentReceiver { device_id, parent } => {
            repository::set_parent_receiver(connection, device_id, parent.as_ref())?;
        }
        StorageCommand::RecordBattery { reading } => {
            record_battery(connection, reading)?;
        }
        StorageCommand::PutNotificationState(state) => {
            repository::upsert_notification_state(connection, state)?;
        }
        _ => warn!("non-batch storage command reached apply_command"),
    }
    Ok(())
}

fn record_battery(connection: &Connection, reading: &BatteryRow) -> Result<(), StorageError> {
    repository::upsert_battery_latest(connection, reading, repository::unix_millis_now())?;

    let last = repository::last_history(connection, &reading.device_id, reading.slot)?;
    let changed = last.is_none_or(|last| {
        last.percent != reading.percent
            || last.charging != reading.charging
            || last.source != reading.source
            || reading.observed_at.saturating_sub(last.observed_at) >= HISTORY_HEARTBEAT_MS
    });
    if changed {
        repository::insert_history(connection, reading)?;
    }
    Ok(())
}

fn resolve_identity(
    connection: &mut Connection,
    profile: &DeviceProfile,
    keys: &[HardwareKey],
) -> Result<DeviceId, StorageError> {
    // Each store operation commits independently. This keeps the resolver
    // usable both inside and outside an explicit transaction.
    let store = SqliteIdentityStore::new(connection);
    let mut resolver = IdentityResolver::new(store);
    resolver
        .resolve(profile, keys)
        .map_err(|error| StorageError::Identity(error.to_string()))
}

fn maintenance(connection: &Connection, retention_days: u16) {
    let cutoff = repository::unix_millis_now() - i64::from(retention_days) * 24 * 60 * 60 * 1000;
    match repository::purge_history(connection, cutoff) {
        Ok(removed) => info!(removed, "purged expired battery history"),
        Err(error) => warn!(%error, "failed to purge battery history"),
    }

    if let Err(error) = connection.execute_batch("PRAGMA wal_checkpoint(PASSIVE); PRAGMA optimize;")
    {
        warn!(%error, "database maintenance failed");
    }
}

#[cfg(test)]
mod tests {
    use rusqlite::Connection;

    use crate::{
        core::{
            battery::{BatterySlot, Confidence},
            device::{DeviceCategory, Transport},
            identity::DeviceProfile,
        },
        storage::Storage,
    };

    use super::*;

    fn temporary_storage() -> (tempfile::TempDir, Storage, PathBuf) {
        let directory = tempfile::tempdir().expect("temp dir");
        let path = directory.path().join("wdm.db");
        let storage = Storage::open(&path, 30).expect("open storage");
        (directory, storage, path)
    }

    fn profile() -> DeviceProfile {
        DeviceProfile::new("Test mouse", DeviceCategory::Mouse).with_provider("test")
    }

    fn reading(device: &DeviceId, percent: u8, observed_at: i64) -> BatteryRow {
        BatteryRow {
            device_id: device.clone(),
            slot: BatterySlot::Main,
            percent,
            charging: Some(false),
            confidence: Confidence::High,
            source: "test".into(),
            observed_at,
        }
    }

    #[test]
    fn resolves_identity_and_deduplicates_history() {
        let (_directory, storage, path) = temporary_storage();
        let writer = storage.handle().expect("writer");
        let now = repository::unix_millis_now();
        let device = writer
            .resolve_identity(
                &profile(),
                &[HardwareKey::WindowsContainerId("container-1".into())],
            )
            .expect("identity");

        writer
            .record_battery(reading(&device, 50, now))
            .expect("first reading");
        writer
            .record_battery(reading(&device, 50, now + 1_000))
            .expect("duplicate reading");
        writer
            .record_battery(reading(&device, 49, now + 2_000))
            .expect("changed reading");
        writer.flush().expect("flush");

        let connection = Connection::open(&path).expect("read connection");
        assert_eq!(
            repository::history_count(&connection, &device).expect("count"),
            2
        );
        let latest = repository::battery_latest(&connection, &device).expect("latest");
        assert_eq!(latest.len(), 1);
        assert_eq!(latest[0].percent, 49);
    }

    #[test]
    fn resolves_identity_stably_across_calls() {
        let (_directory, storage, _path) = temporary_storage();
        let writer = storage.handle().expect("writer");
        let keys = [HardwareKey::BluetoothMac("AA:BB:CC".into())];

        let first = writer.resolve_identity(&profile(), &keys).expect("first");
        let second = writer.resolve_identity(&profile(), &keys).expect("second");

        assert_eq!(first, second);
    }

    #[test]
    fn merges_devices_found_through_two_transports() {
        let (_directory, storage, path) = temporary_storage();
        let writer = storage.handle().expect("writer");

        let ble = writer
            .resolve_identity(&profile(), &[HardwareKey::WindowsContainerId("ble".into())])
            .expect("ble");
        // `first_seen_at` has millisecond resolution; keep the ordering stable.
        std::thread::sleep(std::time::Duration::from_millis(2));
        let dongle = writer
            .resolve_identity(
                &profile(),
                &[HardwareKey::WindowsContainerId("dongle".into())],
            )
            .expect("dongle");
        assert_ne!(ble, dongle);

        let merged = writer
            .resolve_identity(
                &profile(),
                &[
                    HardwareKey::WindowsContainerId("ble".into()),
                    HardwareKey::WindowsContainerId("dongle".into()),
                ],
            )
            .expect("merge");

        assert_eq!(merged, ble);
        writer.flush().expect("flush");

        let connection = Connection::open(&path).expect("read connection");
        assert_eq!(
            repository::list_devices(&connection)
                .expect("devices")
                .len(),
            1
        );
        assert_eq!(
            repository::list_aliases(&connection, &merged)
                .expect("aliases")
                .len(),
            2
        );
    }

    #[test]
    fn purges_expired_history_only() {
        let (_directory, storage, path) = temporary_storage();
        let writer = storage.handle().expect("writer");
        let now = repository::unix_millis_now();
        let device = writer
            .resolve_identity(&profile(), &[HardwareKey::InterfacePath("path-1".into())])
            .expect("identity");

        writer
            .record_battery(reading(&device, 80, now - 40 * 24 * 60 * 60 * 1000))
            .expect("old reading");
        writer
            .record_battery(reading(&device, 70, now))
            .expect("fresh reading");
        writer.flush().expect("flush");

        let removed = writer
            .purge_history(now - 30 * 24 * 60 * 60 * 1000)
            .expect("purge");
        assert_eq!(removed, 1);

        let connection = Connection::open(&path).expect("read connection");
        assert_eq!(
            repository::history_count(&connection, &device).expect("count"),
            1
        );
    }

    #[test]
    fn unmerges_an_alias_into_a_new_device() {
        let (_directory, storage, path) = temporary_storage();
        let writer = storage.handle().expect("writer");
        let device = writer
            .resolve_identity(
                &profile(),
                &[
                    HardwareKey::WindowsContainerId("first".into()),
                    HardwareKey::BluetoothMac("AA".into()),
                ],
            )
            .expect("identity");
        writer.flush().expect("flush");

        let connection = Connection::open(&path).expect("read connection");
        let aliases = repository::list_aliases(&connection, &device).expect("aliases");
        let alias_id = aliases
            .iter()
            .find(|alias| alias.key_type == "bt_mac")
            .expect("bt alias")
            .id;
        drop(connection);

        let new_device = writer
            .unmerge_alias(alias_id)
            .expect("unmerge")
            .expect("id");
        writer.flush().expect("flush");

        let connection = Connection::open(&path).expect("read connection");
        assert_eq!(
            repository::list_aliases(&connection, &new_device)
                .expect("new aliases")
                .len(),
            1
        );
        assert_eq!(
            repository::list_aliases(&connection, &device)
                .expect("old aliases")
                .len(),
            1
        );
    }

    #[test]
    fn transport_and_category_values_roundtrip() {
        assert_eq!(Transport::parse("ble"), Some(Transport::Ble));
        assert_eq!(
            DeviceCategory::parse("receiver"),
            Some(DeviceCategory::Receiver)
        );
    }
}
