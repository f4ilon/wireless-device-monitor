//! SQLite DDL for the current schema version.

/// Version written to `PRAGMA user_version`.
pub const SCHEMA_VERSION: u32 = 1;

/// Complete schema for version 1.
///
/// See `docs/database.md` for the rationale behind each table.
pub const DDL_V1: &str = r#"
CREATE TABLE IF NOT EXISTS devices (
    id                    TEXT PRIMARY KEY NOT NULL,
    canonical_name        TEXT NOT NULL,
    custom_name           TEXT,
    vendor                TEXT,
    model                 TEXT,
    category              TEXT NOT NULL DEFAULT 'other'
                          CHECK (category IN (
                              'mouse', 'keyboard', 'headset', 'earbuds',
                              'gamepad', 'stylus', 'speaker', 'receiver', 'other'
                          )),
    parent_receiver_id    TEXT REFERENCES devices(id) ON DELETE SET NULL,
    active_transport      TEXT NOT NULL DEFAULT 'unknown'
                          CHECK (active_transport IN (
                              'bt_classic', 'ble', 'usb_hid',
                              'usb_receiver_24ghz', 'wifi', 'unknown'
                          )),
    battery_capability    TEXT NOT NULL DEFAULT 'unknown'
                          CHECK (battery_capability IN ('known', 'unsupported', 'unknown')),
    last_connection_state TEXT NOT NULL DEFAULT 'unknown'
                          CHECK (last_connection_state IN (
                              'connected', 'sleeping', 'paired', 'disconnected', 'unknown'
                          )),
    is_hidden             INTEGER NOT NULL DEFAULT 0 CHECK (is_hidden IN (0, 1)),
    is_favorite           INTEGER NOT NULL DEFAULT 0 CHECK (is_favorite IN (0, 1)),
    low_battery_threshold INTEGER CHECK (
                              low_battery_threshold IS NULL
                              OR (low_battery_threshold BETWEEN 1 AND 99)
                          ),
    first_seen_at         INTEGER NOT NULL,
    last_seen_at          INTEGER NOT NULL,
    last_connected_at     INTEGER
);

CREATE INDEX IF NOT EXISTS idx_devices_parent_receiver
    ON devices(parent_receiver_id)
    WHERE parent_receiver_id IS NOT NULL;

CREATE INDEX IF NOT EXISTS idx_devices_visible_sort
    ON devices(is_hidden, is_favorite DESC, last_seen_at DESC);

CREATE TABLE IF NOT EXISTS device_aliases (
    id                 INTEGER PRIMARY KEY AUTOINCREMENT,
    device_id          TEXT NOT NULL REFERENCES devices(id) ON DELETE CASCADE,
    key_type           TEXT NOT NULL
                       CHECK (key_type IN (
                           'container_id',
                           'bt_mac',
                           'usb_vid_pid_serial',
                           'receiver_slot',
                           'pnp_instance',
                           'hid_interface'
                       )),
    key_value          TEXT NOT NULL,
    transport          TEXT NOT NULL
                       CHECK (transport IN (
                           'bt_classic', 'ble', 'usb_hid',
                           'usb_receiver_24ghz', 'wifi', 'unknown'
                       )),
    provider           TEXT NOT NULL,
    vid                INTEGER CHECK (vid IS NULL OR (vid BETWEEN 0 AND 65535)),
    pid                INTEGER CHECK (pid IS NULL OR (pid BETWEEN 0 AND 65535)),
    receiver_slot      INTEGER CHECK (receiver_slot IS NULL OR (receiver_slot BETWEEN 0 AND 16)),
    is_manual_override INTEGER NOT NULL DEFAULT 0 CHECK (is_manual_override IN (0, 1)),
    first_seen_at      INTEGER NOT NULL,
    last_seen_at       INTEGER NOT NULL,
    UNIQUE (key_type, key_value)
);

CREATE INDEX IF NOT EXISTS idx_device_aliases_device_id
    ON device_aliases(device_id);

CREATE INDEX IF NOT EXISTS idx_device_aliases_vid_pid
    ON device_aliases(vid, pid)
    WHERE vid IS NOT NULL AND pid IS NOT NULL;

CREATE TABLE IF NOT EXISTS battery_latest (
    device_id       TEXT NOT NULL REFERENCES devices(id) ON DELETE CASCADE,
    slot            TEXT NOT NULL DEFAULT 'main'
                    CHECK (slot IN ('main', 'left', 'right', 'case')),
    percent         INTEGER NOT NULL CHECK (percent BETWEEN 0 AND 100),
    is_charging     INTEGER CHECK (is_charging IS NULL OR is_charging IN (0, 1)),
    confidence      INTEGER NOT NULL CHECK (confidence IN (1, 2, 3)),
    source_provider TEXT NOT NULL,
    observed_at     INTEGER NOT NULL,
    updated_at      INTEGER NOT NULL,
    PRIMARY KEY (device_id, slot)
) WITHOUT ROWID;

CREATE TABLE IF NOT EXISTS battery_history (
    id              INTEGER PRIMARY KEY AUTOINCREMENT,
    device_id       TEXT NOT NULL REFERENCES devices(id) ON DELETE CASCADE,
    slot            TEXT NOT NULL DEFAULT 'main'
                    CHECK (slot IN ('main', 'left', 'right', 'case')),
    percent         INTEGER NOT NULL CHECK (percent BETWEEN 0 AND 100),
    is_charging     INTEGER CHECK (is_charging IS NULL OR is_charging IN (0, 1)),
    confidence      INTEGER NOT NULL CHECK (confidence IN (1, 2, 3)),
    source_provider TEXT NOT NULL,
    observed_at     INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_battery_history_device_slot_time
    ON battery_history(device_id, slot, observed_at DESC);

CREATE INDEX IF NOT EXISTS idx_battery_history_observed_at
    ON battery_history(observed_at);

CREATE TABLE IF NOT EXISTS notification_state (
    device_id          TEXT NOT NULL REFERENCES devices(id) ON DELETE CASCADE,
    slot               TEXT NOT NULL DEFAULT 'main'
                       CHECK (slot IN ('main', 'left', 'right', 'case')),
    alert_kind         TEXT NOT NULL
                       CHECK (alert_kind IN ('low_battery', 'critical_battery')),
    is_armed           INTEGER NOT NULL DEFAULT 1 CHECK (is_armed IN (0, 1)),
    last_triggered_at  INTEGER,
    last_triggered_pct INTEGER CHECK (
                           last_triggered_pct IS NULL
                           OR (last_triggered_pct BETWEEN 0 AND 100)
                       ),
    PRIMARY KEY (device_id, slot, alert_kind)
) WITHOUT ROWID;
"#;
