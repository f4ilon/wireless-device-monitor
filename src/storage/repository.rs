//! Typed queries for the WDM SQLite schema.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rusqlite::{Connection, OptionalExtension, Row, params, types::Type};
use uuid::Uuid;

use crate::core::{
    battery::{BatterySlot, Confidence},
    connection::ConnectionState,
    device::{DeviceCategory, DeviceId, ProviderId, Transport},
    identity::HardwareKey,
};

use super::StorageError;

/// Whether a device can report a battery level.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BatteryCapability {
    Known,
    Unsupported,
    Unknown,
}

impl BatteryCapability {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Known => "known",
            Self::Unsupported => "unsupported",
            Self::Unknown => "unknown",
        }
    }

    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "known" => Some(Self::Known),
            "unsupported" => Some(Self::Unsupported),
            "unknown" => Some(Self::Unknown),
            _ => None,
        }
    }
}

/// A logical device row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceRow {
    pub id: DeviceId,
    pub canonical_name: String,
    pub custom_name: Option<String>,
    pub vendor: Option<String>,
    pub model: Option<String>,
    pub category: DeviceCategory,
    pub parent_receiver_id: Option<DeviceId>,
    pub active_transport: Transport,
    pub battery_capability: BatteryCapability,
    pub last_connection_state: ConnectionState,
    pub is_hidden: bool,
    pub is_favorite: bool,
    pub low_battery_threshold: Option<u8>,
    pub first_seen_at: i64,
    pub last_seen_at: i64,
    pub last_connected_at: Option<i64>,
}

impl DeviceRow {
    #[must_use]
    pub fn display_name(&self) -> &str {
        self.custom_name.as_deref().unwrap_or(&self.canonical_name)
    }
}

/// Values required to insert a new logical device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewDevice {
    pub canonical_name: String,
    pub custom_name: Option<String>,
    pub vendor: Option<String>,
    pub model: Option<String>,
    pub category: DeviceCategory,
    pub parent_receiver_id: Option<DeviceId>,
    pub active_transport: Transport,
    pub battery_capability: BatteryCapability,
    pub connection: ConnectionState,
    pub first_seen_at: i64,
    pub last_seen_at: i64,
}

impl NewDevice {
    #[must_use]
    pub fn new(
        canonical_name: impl Into<String>,
        category: DeviceCategory,
        transport: Transport,
        now: i64,
    ) -> Self {
        Self {
            canonical_name: canonical_name.into(),
            custom_name: None,
            vendor: None,
            model: None,
            category,
            parent_receiver_id: None,
            active_transport: transport,
            battery_capability: BatteryCapability::Unknown,
            connection: ConnectionState::Unknown,
            first_seen_at: now,
            last_seen_at: now,
        }
    }
}

/// A persisted hardware alias.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AliasRow {
    pub id: i64,
    pub device_id: DeviceId,
    pub key_type: String,
    pub key_value: String,
    pub transport: Transport,
    pub provider: ProviderId,
    pub vid: Option<u16>,
    pub pid: Option<u16>,
    pub receiver_slot: Option<u8>,
    pub is_manual_override: bool,
    pub first_seen_at: i64,
    pub last_seen_at: i64,
}

/// Values required to insert or refresh a hardware alias.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewAlias {
    pub device_id: DeviceId,
    pub key_type: String,
    pub key_value: String,
    pub transport: Transport,
    pub provider: ProviderId,
    pub vid: Option<u16>,
    pub pid: Option<u16>,
    pub receiver_slot: Option<u8>,
    pub is_manual_override: bool,
    pub first_seen_at: i64,
    pub last_seen_at: i64,
}

impl NewAlias {
    #[must_use]
    pub fn from_key(
        device_id: &DeviceId,
        key: &HardwareKey,
        provider: &ProviderId,
        transport: Transport,
        now: i64,
    ) -> Self {
        let (vid, pid) = key
            .vid_pid()
            .map_or((None, None), |(vid, pid)| (Some(vid), Some(pid)));
        Self {
            device_id: device_id.clone(),
            key_type: key.key_type().to_owned(),
            key_value: key.key_value(),
            transport,
            provider: provider.clone(),
            vid,
            pid,
            receiver_slot: key.receiver_slot(),
            is_manual_override: false,
            first_seen_at: now,
            last_seen_at: now,
        }
    }
}

/// A battery reading stored in `battery_latest` or `battery_history`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BatteryRow {
    pub device_id: DeviceId,
    pub slot: BatterySlot,
    pub percent: u8,
    pub charging: Option<bool>,
    pub confidence: Confidence,
    pub source: ProviderId,
    pub observed_at: i64,
}

/// A row from `battery_history`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryRow {
    pub id: i64,
    pub device_id: DeviceId,
    pub slot: BatterySlot,
    pub percent: u8,
    pub charging: Option<bool>,
    pub confidence: Confidence,
    pub source: ProviderId,
    pub observed_at: i64,
}

/// Kind of persistent notification alert.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AlertKind {
    LowBattery,
    CriticalBattery,
}

impl AlertKind {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::LowBattery => "low_battery",
            Self::CriticalBattery => "critical_battery",
        }
    }

    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "low_battery" => Some(Self::LowBattery),
            "critical_battery" => Some(Self::CriticalBattery),
            _ => None,
        }
    }
}

/// Persisted notification hysteresis state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotificationStateRow {
    pub device_id: DeviceId,
    pub slot: BatterySlot,
    pub alert_kind: AlertKind,
    pub is_armed: bool,
    pub last_triggered_at: Option<i64>,
    pub last_triggered_pct: Option<u8>,
}

/// Current Unix time in milliseconds.
#[must_use]
pub fn unix_millis_now() -> i64 {
    unix_millis(SystemTime::now())
}

/// Converts `SystemTime` to Unix milliseconds, saturating at the epoch.
#[must_use]
pub fn unix_millis(time: SystemTime) -> i64 {
    time.duration_since(UNIX_EPOCH).map_or(0, |duration| {
        i64::try_from(duration.as_millis()).unwrap_or(i64::MAX)
    })
}

/// Converts Unix milliseconds back to `SystemTime`.
#[must_use]
pub fn system_time(millis: i64) -> SystemTime {
    UNIX_EPOCH + Duration::from_millis(u64::try_from(millis).unwrap_or(0))
}

/// Inserts a new device and returns its generated identifier.
///
/// # Errors
///
/// Returns a storage error when the insert fails.
pub fn insert_device(
    connection: &Connection,
    device: &NewDevice,
) -> Result<DeviceId, StorageError> {
    let id = DeviceId::new(Uuid::new_v4().to_string());
    connection.execute(
        "INSERT INTO devices (
             id, canonical_name, custom_name, vendor, model, category,
             parent_receiver_id, active_transport, battery_capability,
             last_connection_state, first_seen_at, last_seen_at, last_connected_at
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
        params![
            id.as_str(),
            device.canonical_name,
            device.custom_name,
            device.vendor,
            device.model,
            device.category.as_str(),
            device.parent_receiver_id.as_ref().map(DeviceId::as_str),
            device.active_transport.as_str(),
            device.battery_capability.as_str(),
            device.connection.as_str(),
            device.first_seen_at,
            device.last_seen_at,
            device.connection.is_active().then_some(device.last_seen_at),
        ],
    )?;
    Ok(id)
}

/// Reads one device by identifier.
///
/// # Errors
///
/// Returns a storage error when the query fails or a stored value is invalid.
pub fn get_device(
    connection: &Connection,
    device_id: &DeviceId,
) -> Result<Option<DeviceRow>, StorageError> {
    connection
        .query_row(
            "SELECT id, canonical_name, custom_name, vendor, model, category,
                    parent_receiver_id, active_transport, battery_capability,
                    last_connection_state, is_hidden, is_favorite,
                    low_battery_threshold, first_seen_at, last_seen_at, last_connected_at
             FROM devices WHERE id = ?1",
            [device_id.as_str()],
            map_device,
        )
        .optional()
        .map_err(StorageError::from)
}

/// Lists devices in the UI sort order.
///
/// # Errors
///
/// Returns a storage error when the query fails or a stored value is invalid.
pub fn list_devices(connection: &Connection) -> Result<Vec<DeviceRow>, StorageError> {
    let mut statement = connection.prepare(
        "SELECT id, canonical_name, custom_name, vendor, model, category,
                parent_receiver_id, active_transport, battery_capability,
                last_connection_state, is_hidden, is_favorite,
                low_battery_threshold, first_seen_at, last_seen_at, last_connected_at
         FROM devices
         ORDER BY is_hidden ASC, is_favorite DESC, last_seen_at DESC, canonical_name ASC",
    )?;
    let rows = statement.query_map([], map_device)?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(StorageError::from)
}

/// Updates the aggregated connection state and last-seen timestamp.
///
/// # Errors
///
/// Returns a storage error when the update fails.
pub fn update_device_connection(
    connection: &Connection,
    device_id: &DeviceId,
    state: ConnectionState,
    now: i64,
) -> Result<(), StorageError> {
    connection.execute(
        "UPDATE devices
         SET last_connection_state = ?2,
             last_seen_at = ?3,
             last_connected_at = CASE WHEN ?4 THEN ?3 ELSE last_connected_at END
         WHERE id = ?1",
        params![device_id.as_str(), state.as_str(), now, state.is_active()],
    )?;
    Ok(())
}

/// Stores the canonical metadata shown in the UI.
///
/// # Errors
///
/// Returns a storage error when the update fails.
#[allow(clippy::too_many_arguments)]
pub fn update_device_metadata(
    connection: &Connection,
    device_id: &DeviceId,
    canonical_name: &str,
    vendor: Option<&str>,
    model: Option<&str>,
    category: DeviceCategory,
    transport: Transport,
) -> Result<(), StorageError> {
    connection.execute(
        "UPDATE devices
         SET canonical_name = ?2,
             vendor = ?3,
             model = ?4,
             category = ?5,
             active_transport = ?6
         WHERE id = ?1",
        params![
            device_id.as_str(),
            canonical_name,
            vendor,
            model,
            category.as_str(),
            transport.as_str(),
        ],
    )?;
    Ok(())
}

/// Stores the receiver a device is connected through.
///
/// # Errors
///
/// Returns a storage error when the update fails.
pub fn set_parent_receiver(
    connection: &Connection,
    device_id: &DeviceId,
    parent: Option<&DeviceId>,
) -> Result<(), StorageError> {
    connection.execute(
        "UPDATE devices SET parent_receiver_id = ?2 WHERE id = ?1",
        params![device_id.as_str(), parent.map(DeviceId::as_str)],
    )?;
    Ok(())
}

/// Stores whether a device is hidden from the main list.
///
/// # Errors
///
/// Returns a storage error when the update fails.
pub fn set_device_hidden(
    connection: &Connection,
    device_id: &DeviceId,
    hidden: bool,
) -> Result<(), StorageError> {
    connection.execute(
        "UPDATE devices SET is_hidden = ?2 WHERE id = ?1",
        params![device_id.as_str(), hidden],
    )?;
    Ok(())
}

/// Stores a user-defined device name.
///
/// # Errors
///
/// Returns a storage error when the update fails.
pub fn set_custom_name(
    connection: &Connection,
    device_id: &DeviceId,
    name: Option<&str>,
) -> Result<(), StorageError> {
    connection.execute(
        "UPDATE devices SET custom_name = ?2 WHERE id = ?1",
        params![device_id.as_str(), name],
    )?;
    Ok(())
}

/// Deletes a device and all dependent rows.
///
/// # Errors
///
/// Returns a storage error when the delete fails.
pub fn forget_device(connection: &Connection, device_id: &DeviceId) -> Result<bool, StorageError> {
    let deleted = connection.execute("DELETE FROM devices WHERE id = ?1", [device_id.as_str()])?;
    Ok(deleted > 0)
}

/// Finds a device bound to a hardware key.
///
/// # Errors
///
/// Returns a storage error when the query fails.
pub fn find_device_by_alias(
    connection: &Connection,
    key_type: &str,
    key_value: &str,
) -> Result<Option<DeviceId>, StorageError> {
    connection
        .query_row(
            "SELECT device_id FROM device_aliases WHERE key_type = ?1 AND key_value = ?2",
            params![key_type, key_value],
            |row| row.get::<_, String>(0),
        )
        .optional()
        .map(|value| value.map(DeviceId::new))
        .map_err(StorageError::from)
}

/// Finds a device bound to a hardware key together with its first-seen time.
///
/// # Errors
///
/// Returns a storage error when the query fails.
pub fn find_device_and_age_by_alias(
    connection: &Connection,
    key_type: &str,
    key_value: &str,
) -> Result<Option<(DeviceId, i64)>, StorageError> {
    connection
        .query_row(
            "SELECT devices.id, devices.first_seen_at
             FROM device_aliases
             JOIN devices ON devices.id = device_aliases.device_id
             WHERE device_aliases.key_type = ?1 AND device_aliases.key_value = ?2",
            params![key_type, key_value],
            |row| Ok((DeviceId::new(row.get::<_, String>(0)?), row.get(1)?)),
        )
        .optional()
        .map_err(StorageError::from)
}

/// Inserts an alias, refreshing `last_seen_at` when the key already exists.
///
/// The existing device binding is intentionally preserved so that a stale
/// provider cannot steal an alias from another device.
///
/// # Errors
///
/// Returns a storage error when the insert fails.
pub fn upsert_alias(connection: &Connection, alias: &NewAlias) -> Result<(), StorageError> {
    connection.execute(
        "INSERT INTO device_aliases (
             device_id, key_type, key_value, transport, provider, vid, pid,
             receiver_slot, is_manual_override, first_seen_at, last_seen_at
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
         ON CONFLICT(key_type, key_value) DO UPDATE SET
             last_seen_at = MAX(device_aliases.last_seen_at, excluded.last_seen_at),
             transport = excluded.transport,
             provider = excluded.provider,
             vid = excluded.vid,
             pid = excluded.pid,
             receiver_slot = excluded.receiver_slot",
        params![
            alias.device_id.as_str(),
            alias.key_type,
            alias.key_value,
            alias.transport.as_str(),
            alias.provider.as_str(),
            alias.vid,
            alias.pid,
            alias.receiver_slot,
            alias.is_manual_override,
            alias.first_seen_at,
            alias.last_seen_at,
        ],
    )?;
    Ok(())
}

/// Lists aliases bound to a device.
///
/// # Errors
///
/// Returns a storage error when the query fails.
pub fn list_aliases(
    connection: &Connection,
    device_id: &DeviceId,
) -> Result<Vec<AliasRow>, StorageError> {
    let mut statement = connection.prepare(
        "SELECT id, device_id, key_type, key_value, transport, provider, vid, pid,
                receiver_slot, is_manual_override, first_seen_at, last_seen_at
         FROM device_aliases WHERE device_id = ?1 ORDER BY id",
    )?;
    let rows = statement.query_map([device_id.as_str()], map_alias)?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(StorageError::from)
}

/// Returns one alias by its primary key.
///
/// # Errors
///
/// Returns a storage error when the query fails.
pub fn alias_by_id(
    connection: &Connection,
    alias_id: i64,
) -> Result<Option<AliasRow>, StorageError> {
    connection
        .query_row(
            "SELECT id, device_id, key_type, key_value, transport, provider, vid, pid,
                    receiver_slot, is_manual_override, first_seen_at, last_seen_at
             FROM device_aliases WHERE id = ?1",
            [alias_id],
            map_alias,
        )
        .optional()
        .map_err(StorageError::from)
}

/// Moves an alias to another device (manual merge).
///
/// # Errors
///
/// Returns a storage error when the update fails.
pub fn move_alias(
    connection: &Connection,
    alias_id: i64,
    device_id: &DeviceId,
) -> Result<bool, StorageError> {
    let updated = connection.execute(
        "UPDATE device_aliases SET device_id = ?2, is_manual_override = 1 WHERE id = ?1",
        params![alias_id, device_id.as_str()],
    )?;
    Ok(updated > 0)
}

/// Updates `battery_latest` for one slot.
///
/// # Errors
///
/// Returns a storage error when the upsert fails.
pub fn upsert_battery_latest(
    connection: &Connection,
    reading: &BatteryRow,
    updated_at: i64,
) -> Result<(), StorageError> {
    connection.execute(
        "INSERT INTO battery_latest (
             device_id, slot, percent, is_charging, confidence,
             source_provider, observed_at, updated_at
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
         ON CONFLICT(device_id, slot) DO UPDATE SET
             percent = excluded.percent,
             is_charging = excluded.is_charging,
             confidence = excluded.confidence,
             source_provider = excluded.source_provider,
             observed_at = excluded.observed_at,
             updated_at = excluded.updated_at",
        params![
            reading.device_id.as_str(),
            reading.slot.as_str(),
            reading.percent,
            reading.charging,
            reading.confidence.rank(),
            reading.source.as_str(),
            reading.observed_at,
            updated_at,
        ],
    )?;
    Ok(())
}

/// Lists the latest known battery readings for a device.
///
/// # Errors
///
/// Returns a storage error when the query fails.
pub fn battery_latest(
    connection: &Connection,
    device_id: &DeviceId,
) -> Result<Vec<BatteryRow>, StorageError> {
    let mut statement = connection.prepare(
        "SELECT device_id, slot, percent, is_charging, confidence, source_provider, observed_at
         FROM battery_latest WHERE device_id = ?1 ORDER BY slot",
    )?;
    let rows = statement.query_map([device_id.as_str()], map_battery)?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(StorageError::from)
}

/// Returns the most recent history point for a device slot.
///
/// # Errors
///
/// Returns a storage error when the query fails.
pub fn last_history(
    connection: &Connection,
    device_id: &DeviceId,
    slot: BatterySlot,
) -> Result<Option<HistoryRow>, StorageError> {
    connection
        .query_row(
            "SELECT id, device_id, slot, percent, is_charging, confidence,
                    source_provider, observed_at
             FROM battery_history
             WHERE device_id = ?1 AND slot = ?2
             ORDER BY observed_at DESC, id DESC
             LIMIT 1",
            params![device_id.as_str(), slot.as_str()],
            map_history,
        )
        .optional()
        .map_err(StorageError::from)
}

/// Appends one battery history point.
///
/// # Errors
///
/// Returns a storage error when the insert fails.
pub fn insert_history(connection: &Connection, reading: &BatteryRow) -> Result<i64, StorageError> {
    connection.execute(
        "INSERT INTO battery_history (
             device_id, slot, percent, is_charging, confidence, source_provider, observed_at
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            reading.device_id.as_str(),
            reading.slot.as_str(),
            reading.percent,
            reading.charging,
            reading.confidence.rank(),
            reading.source.as_str(),
            reading.observed_at,
        ],
    )?;
    Ok(connection.last_insert_rowid())
}

/// Reads history points newer than `since`, oldest first.
///
/// # Errors
///
/// Returns a storage error when the query fails.
pub fn history_since(
    connection: &Connection,
    device_id: &DeviceId,
    slot: BatterySlot,
    since: i64,
    limit: usize,
) -> Result<Vec<HistoryRow>, StorageError> {
    let mut statement = connection.prepare(
        "SELECT id, device_id, slot, percent, is_charging, confidence,
                source_provider, observed_at
         FROM battery_history
         WHERE device_id = ?1 AND slot = ?2 AND observed_at >= ?3
         ORDER BY observed_at ASC, id ASC
         LIMIT ?4",
    )?;
    let rows = statement.query_map(
        params![device_id.as_str(), slot.as_str(), since, limit as i64],
        map_history,
    )?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(StorageError::from)
}

/// Counts stored history points for a device.
///
/// # Errors
///
/// Returns a storage error when the query fails.
pub fn history_count(connection: &Connection, device_id: &DeviceId) -> Result<i64, StorageError> {
    connection
        .query_row(
            "SELECT COUNT(*) FROM battery_history WHERE device_id = ?1",
            [device_id.as_str()],
            |row| row.get(0),
        )
        .map_err(StorageError::from)
}

/// Deletes history points older than `older_than`.
///
/// # Errors
///
/// Returns a storage error when the delete fails.
pub fn purge_history(connection: &Connection, older_than: i64) -> Result<usize, StorageError> {
    connection
        .execute(
            "DELETE FROM battery_history WHERE observed_at < ?1",
            [older_than],
        )
        .map_err(StorageError::from)
}

/// Lists all persisted notification hysteresis states.
///
/// # Errors
///
/// Returns a storage error when the query fails.
pub fn list_notification_states(
    connection: &Connection,
) -> Result<Vec<NotificationStateRow>, StorageError> {
    let mut statement = connection.prepare(
        "SELECT device_id, slot, alert_kind, is_armed, last_triggered_at,
                last_triggered_pct
         FROM notification_state",
    )?;
    let rows = statement.query_map([], map_notification)?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(StorageError::from)
}

/// Stores whether a device shows its own battery icon in the tray.
///
/// # Errors
///
/// Returns a storage error when the update fails.
pub fn set_device_favorite(
    connection: &Connection,
    device_id: &DeviceId,
    favorite: bool,
) -> Result<(), StorageError> {
    connection.execute(
        "UPDATE devices SET is_favorite = ?2 WHERE id = ?1",
        params![device_id.as_str(), favorite],
    )?;
    Ok(())
}

/// Stores a per-device low-battery threshold override; `None` falls back to
/// the global configuration value.
///
/// # Errors
///
/// Returns a storage error when the update fails.
pub fn set_low_battery_threshold(
    connection: &Connection,
    device_id: &DeviceId,
    threshold: Option<u8>,
) -> Result<(), StorageError> {
    connection.execute(
        "UPDATE devices SET low_battery_threshold = ?2 WHERE id = ?1",
        params![device_id.as_str(), threshold],
    )?;
    Ok(())
}

/// Reads notification hysteresis state.
///
/// # Errors
///
/// Returns a storage error when the query fails.
pub fn notification_state(
    connection: &Connection,
    device_id: &DeviceId,
    slot: BatterySlot,
    alert_kind: AlertKind,
) -> Result<Option<NotificationStateRow>, StorageError> {
    connection
        .query_row(
            "SELECT device_id, slot, alert_kind, is_armed, last_triggered_at,
                    last_triggered_pct
             FROM notification_state
             WHERE device_id = ?1 AND slot = ?2 AND alert_kind = ?3",
            params![device_id.as_str(), slot.as_str(), alert_kind.as_str()],
            map_notification,
        )
        .optional()
        .map_err(StorageError::from)
}

/// Writes notification hysteresis state.
///
/// # Errors
///
/// Returns a storage error when the upsert fails.
pub fn upsert_notification_state(
    connection: &Connection,
    state: &NotificationStateRow,
) -> Result<(), StorageError> {
    connection.execute(
        "INSERT INTO notification_state (
             device_id, slot, alert_kind, is_armed, last_triggered_at, last_triggered_pct
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT(device_id, slot, alert_kind) DO UPDATE SET
             is_armed = excluded.is_armed,
             last_triggered_at = excluded.last_triggered_at,
             last_triggered_pct = excluded.last_triggered_pct",
        params![
            state.device_id.as_str(),
            state.slot.as_str(),
            state.alert_kind.as_str(),
            state.is_armed,
            state.last_triggered_at,
            state.last_triggered_pct,
        ],
    )?;
    Ok(())
}

/// Moves all data from one logical device into another and deletes the source.
///
/// # Errors
///
/// Returns a storage error when the transaction fails.
pub fn merge_devices(
    connection: &Connection,
    from: &DeviceId,
    into: &DeviceId,
) -> Result<(), StorageError> {
    if from == into {
        return Ok(());
    }

    let transaction = connection.unchecked_transaction()?;
    let from_exists: bool = transaction.query_row(
        "SELECT EXISTS(SELECT 1 FROM devices WHERE id = ?1)",
        [from.as_str()],
        |row| row.get(0),
    )?;
    let into_exists: bool = transaction.query_row(
        "SELECT EXISTS(SELECT 1 FROM devices WHERE id = ?1)",
        [into.as_str()],
        |row| row.get(0),
    )?;
    if !from_exists || !into_exists {
        return Err(StorageError::UnknownDevice(
            if from_exists { into } else { from }.clone(),
        ));
    }

    transaction.execute(
        "UPDATE devices SET
             vendor = COALESCE(vendor, (SELECT vendor FROM devices WHERE id = ?1)),
             model = COALESCE(model, (SELECT model FROM devices WHERE id = ?1)),
             custom_name = COALESCE(custom_name, (SELECT custom_name FROM devices WHERE id = ?1)),
             low_battery_threshold = COALESCE(
                 low_battery_threshold,
                 (SELECT low_battery_threshold FROM devices WHERE id = ?1)
             )
         WHERE id = ?2",
        params![from.as_str(), into.as_str()],
    )?;

    transaction.execute(
        "UPDATE device_aliases SET device_id = ?2 WHERE device_id = ?1",
        params![from.as_str(), into.as_str()],
    )?;

    transaction.execute(
        "DELETE FROM battery_latest
         WHERE device_id = ?1
           AND slot IN (SELECT slot FROM battery_latest WHERE device_id = ?2)",
        params![from.as_str(), into.as_str()],
    )?;
    transaction.execute(
        "UPDATE battery_latest SET device_id = ?2 WHERE device_id = ?1",
        params![from.as_str(), into.as_str()],
    )?;
    transaction.execute(
        "UPDATE battery_history SET device_id = ?2 WHERE device_id = ?1",
        params![from.as_str(), into.as_str()],
    )?;

    transaction.execute(
        "DELETE FROM notification_state
         WHERE device_id = ?1
           AND EXISTS (
               SELECT 1 FROM notification_state target
               WHERE target.device_id = ?2
                 AND target.slot = notification_state.slot
                 AND target.alert_kind = notification_state.alert_kind
           )",
        params![from.as_str(), into.as_str()],
    )?;
    transaction.execute(
        "UPDATE notification_state SET device_id = ?2 WHERE device_id = ?1",
        params![from.as_str(), into.as_str()],
    )?;

    transaction.execute(
        "UPDATE devices SET parent_receiver_id = ?2 WHERE parent_receiver_id = ?1",
        params![from.as_str(), into.as_str()],
    )?;
    transaction.execute("DELETE FROM devices WHERE id = ?1", [from.as_str()])?;
    transaction.commit()?;
    Ok(())
}

/// Splits one alias into a new logical device.
///
/// # Errors
///
/// Returns a storage error when the transaction fails.
pub fn unmerge_alias(
    connection: &Connection,
    alias_id: i64,
    now: i64,
) -> Result<Option<DeviceId>, StorageError> {
    let transaction = connection.unchecked_transaction()?;
    let Some(alias) = alias_by_id(&transaction, alias_id)? else {
        return Ok(None);
    };
    let Some(source) = get_device(&transaction, &alias.device_id)? else {
        return Ok(None);
    };

    let new_device = NewDevice {
        canonical_name: source.canonical_name,
        custom_name: source.custom_name,
        vendor: source.vendor,
        model: source.model,
        category: source.category,
        parent_receiver_id: source.parent_receiver_id,
        active_transport: source.active_transport,
        battery_capability: source.battery_capability,
        connection: source.last_connection_state,
        first_seen_at: now,
        last_seen_at: now,
    };
    let device_id = insert_device(&transaction, &new_device)?;
    transaction.execute(
        "UPDATE device_aliases SET device_id = ?2, is_manual_override = 1 WHERE id = ?1",
        params![alias_id, device_id.as_str()],
    )?;
    transaction.commit()?;
    Ok(Some(device_id))
}

fn map_device(row: &Row<'_>) -> rusqlite::Result<DeviceRow> {
    Ok(DeviceRow {
        id: DeviceId::new(row.get::<_, String>("id")?),
        canonical_name: row.get("canonical_name")?,
        custom_name: row.get("custom_name")?,
        vendor: row.get("vendor")?,
        model: row.get("model")?,
        category: parse_value(row.get("category")?, DeviceCategory::parse, "category")?,
        parent_receiver_id: row
            .get::<_, Option<String>>("parent_receiver_id")?
            .map(DeviceId::new),
        active_transport: parse_value(
            row.get("active_transport")?,
            Transport::parse,
            "active_transport",
        )?,
        battery_capability: parse_value(
            row.get("battery_capability")?,
            BatteryCapability::parse,
            "battery_capability",
        )?,
        last_connection_state: parse_value(
            row.get("last_connection_state")?,
            ConnectionState::parse,
            "last_connection_state",
        )?,
        is_hidden: row.get::<_, i64>("is_hidden")? != 0,
        is_favorite: row.get::<_, i64>("is_favorite")? != 0,
        low_battery_threshold: row
            .get::<_, Option<i64>>("low_battery_threshold")?
            .map(|value| value.clamp(1, 99) as u8),
        first_seen_at: row.get("first_seen_at")?,
        last_seen_at: row.get("last_seen_at")?,
        last_connected_at: row.get("last_connected_at")?,
    })
}

fn map_alias(row: &Row<'_>) -> rusqlite::Result<AliasRow> {
    Ok(AliasRow {
        id: row.get("id")?,
        device_id: DeviceId::new(row.get::<_, String>("device_id")?),
        key_type: row.get("key_type")?,
        key_value: row.get("key_value")?,
        transport: parse_value(row.get("transport")?, Transport::parse, "transport")?,
        provider: ProviderId::new(row.get::<_, String>("provider")?),
        vid: row.get::<_, Option<i64>>("vid")?.map(|value| value as u16),
        pid: row.get::<_, Option<i64>>("pid")?.map(|value| value as u16),
        receiver_slot: row
            .get::<_, Option<i64>>("receiver_slot")?
            .map(|value| value as u8),
        is_manual_override: row.get::<_, i64>("is_manual_override")? != 0,
        first_seen_at: row.get("first_seen_at")?,
        last_seen_at: row.get("last_seen_at")?,
    })
}

fn map_battery(row: &Row<'_>) -> rusqlite::Result<BatteryRow> {
    Ok(BatteryRow {
        device_id: DeviceId::new(row.get::<_, String>("device_id")?),
        slot: parse_value(row.get("slot")?, BatterySlot::parse, "slot")?,
        percent: row.get::<_, i64>("percent")? as u8,
        charging: row
            .get::<_, Option<i64>>("is_charging")?
            .map(|value| value != 0),
        confidence: parse_confidence(row.get("confidence")?)?,
        source: ProviderId::new(row.get::<_, String>("source_provider")?),
        observed_at: row.get("observed_at")?,
    })
}

fn map_history(row: &Row<'_>) -> rusqlite::Result<HistoryRow> {
    Ok(HistoryRow {
        id: row.get("id")?,
        device_id: DeviceId::new(row.get::<_, String>("device_id")?),
        slot: parse_value(row.get("slot")?, BatterySlot::parse, "slot")?,
        percent: row.get::<_, i64>("percent")? as u8,
        charging: row
            .get::<_, Option<i64>>("is_charging")?
            .map(|value| value != 0),
        confidence: parse_confidence(row.get("confidence")?)?,
        source: ProviderId::new(row.get::<_, String>("source_provider")?),
        observed_at: row.get("observed_at")?,
    })
}

fn map_notification(row: &Row<'_>) -> rusqlite::Result<NotificationStateRow> {
    Ok(NotificationStateRow {
        device_id: DeviceId::new(row.get::<_, String>("device_id")?),
        slot: parse_value(row.get("slot")?, BatterySlot::parse, "slot")?,
        alert_kind: parse_value(row.get("alert_kind")?, AlertKind::parse, "alert_kind")?,
        is_armed: row.get::<_, i64>("is_armed")? != 0,
        last_triggered_at: row.get("last_triggered_at")?,
        last_triggered_pct: row
            .get::<_, Option<i64>>("last_triggered_pct")?
            .map(|value| value as u8),
    })
}

fn parse_value<T>(
    value: String,
    parser: impl Fn(&str) -> Option<T>,
    column: &str,
) -> rusqlite::Result<T> {
    parser(&value)
        .ok_or_else(|| rusqlite::Error::InvalidColumnType(0, column.to_owned(), Type::Text))
}

fn parse_confidence(value: i64) -> rusqlite::Result<Confidence> {
    Confidence::from_rank(u8::try_from(value).unwrap_or(0)).ok_or_else(|| {
        rusqlite::Error::InvalidColumnType(0, "confidence".to_owned(), Type::Integer)
    })
}
