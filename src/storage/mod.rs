//! SQLite persistence, schema migrations, and the dedicated writer thread.

pub mod identity;
pub mod migrations;
pub mod repository;
pub mod schema;
pub mod worker;

use std::{
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

use rusqlite::{Connection, OpenFlags};
use thiserror::Error;
use tracing::{info, warn};

use crate::core::{battery::BatterySlot, device::DeviceId};

use migrations::{MigrationOutcome, run as run_migrations};
use repository::{BatteryRow, DeviceRow};
pub use worker::{StorageCommand, StorageWorker};

/// Errors produced by the storage layer.
#[derive(Debug, Error)]
pub enum StorageError {
    #[error("sqlite error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("unknown {kind} value in database: {value}")]
    UnknownValue { kind: &'static str, value: String },
    #[error("device does not exist: {0}")]
    UnknownDevice(DeviceId),
    #[error("database schema is newer ({current}) than supported ({supported})")]
    NewerSchema { current: u32, supported: u32 },
    #[error("identity resolution failed: {0}")]
    Identity(String),
    #[error("storage worker stopped")]
    WorkerStopped,
}

/// Application storage: a reader connection plus the writer thread.
pub struct Storage {
    read: Connection,
    writer: Option<StorageWorker>,
    read_only: bool,
    path: PathBuf,
}

impl Storage {
    /// Opens (and, when needed, creates or recovers) the database.
    ///
    /// # Errors
    ///
    /// Returns an error when the directory or database cannot be created, the
    /// schema cannot be migrated, or the writer thread cannot start.
    pub fn open(path: impl AsRef<Path>, retention_days: u16) -> Result<Self, StorageError> {
        let path = path.as_ref().to_path_buf();
        let mut read = open_checked(&path)?;

        match run_migrations(&mut read, &path)? {
            MigrationOutcome::NewerSchema { current, supported } => {
                warn!(
                    current,
                    supported, "database was written by a newer build; opening read-only"
                );
                drop(read);
                let read = open_read_only(&path)?;
                Ok(Self {
                    read,
                    writer: None,
                    read_only: true,
                    path,
                })
            }
            outcome => {
                info!(?outcome, "database schema is ready");
                let writer = StorageWorker::spawn(path.clone(), retention_days)?;
                Ok(Self {
                    read,
                    writer: Some(writer),
                    read_only: false,
                    path,
                })
            }
        }
    }

    /// Lists persisted devices in UI sort order.
    ///
    /// # Errors
    ///
    /// Returns a storage error when the query fails.
    pub fn devices(&self) -> Result<Vec<DeviceRow>, StorageError> {
        repository::list_devices(&self.read)
    }

    /// Returns the latest battery readings for one device.
    ///
    /// # Errors
    ///
    /// Returns a storage error when the query fails.
    pub fn battery(&self, device_id: &DeviceId) -> Result<Vec<BatteryRow>, StorageError> {
        repository::battery_latest(&self.read, device_id)
    }

    /// Lists the persistent hardware aliases bound to a device.
    ///
    /// # Errors
    ///
    /// Returns a storage error when the query fails.
    pub fn aliases(&self, device_id: &DeviceId) -> Result<Vec<repository::AliasRow>, StorageError> {
        repository::list_aliases(&self.read, device_id)
    }

    /// Lists persisted notification hysteresis states.
    ///
    /// # Errors
    ///
    /// Returns a storage error when the query fails.
    pub fn notification_states(
        &self,
    ) -> Result<Vec<repository::NotificationStateRow>, StorageError> {
        repository::list_notification_states(&self.read)
    }

    /// Returns the history window for one slot.
    ///
    /// # Errors
    ///
    /// Returns a storage error when the query fails.
    pub fn history(
        &self,
        device_id: &DeviceId,
        slot: BatterySlot,
        since: i64,
        limit: usize,
    ) -> Result<Vec<repository::HistoryRow>, StorageError> {
        repository::history_since(&self.read, device_id, slot, since, limit)
    }

    /// Returns the writer handle, or `None` when the database is read-only.
    #[must_use]
    pub fn handle(&self) -> Option<&StorageWorker> {
        self.writer.as_ref()
    }

    /// Whether the database was created by a newer, incompatible build.
    #[must_use]
    pub fn is_read_only(&self) -> bool {
        self.read_only
    }

    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }
}

pub(crate) fn open_connection(path: &Path) -> Result<Connection, StorageError> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let connection = Connection::open(path)?;
    configure(&connection)?;
    Ok(connection)
}

fn open_checked(path: &Path) -> Result<Connection, StorageError> {
    let existed = path.exists();

    let connection = match open_connection(path) {
        Ok(connection) => connection,
        Err(error) if existed => {
            warn!(%error, "database cannot be opened; quarantining");
            quarantine_database(path)?;
            open_connection(path)?
        }
        Err(error) => return Err(error),
    };

    if existed && !quick_check(&connection) {
        warn!("database failed quick_check; recreating");
        drop(connection);
        quarantine_database(path)?;
        return open_connection(path);
    }

    Ok(connection)
}

fn configure(connection: &Connection) -> Result<(), StorageError> {
    connection.busy_timeout(Duration::from_millis(5000))?;
    connection.pragma_update(None, "journal_mode", "WAL")?;
    connection.pragma_update(None, "synchronous", "NORMAL")?;
    connection.pragma_update(None, "foreign_keys", "ON")?;
    connection.pragma_update(None, "temp_store", "MEMORY")?;
    connection.pragma_update(None, "cache_size", -4000)?;
    Ok(())
}

fn open_read_only(path: &Path) -> Result<Connection, StorageError> {
    let connection = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    connection.busy_timeout(Duration::from_millis(1000))?;
    Ok(connection)
}

fn quick_check(connection: &Connection) -> bool {
    connection
        .query_row("PRAGMA quick_check(1)", [], |row| row.get::<_, String>(0))
        .is_ok_and(|result| result == "ok")
}

fn quarantine_database(path: &Path) -> Result<(), StorageError> {
    let timestamp = repository::unix_millis_now();
    for suffix in ["", "-wal", "-shm"] {
        let file = PathBuf::from(format!("{}{suffix}", path.display()));
        if file.exists() {
            let backup = PathBuf::from(format!("{}.corrupt.{timestamp}", file.display()));
            fs::rename(&file, &backup)?;
            warn!(backup = %backup.display(), "moved corrupt database file");
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::fs;

    use tempfile::TempDir;

    use super::*;

    fn temporary_path() -> (TempDir, PathBuf) {
        let directory = tempfile::tempdir().expect("temp dir");
        let path = directory.path().join("wdm.db");
        (directory, path)
    }

    #[test]
    fn creates_a_database_with_the_current_schema() {
        let (_directory, path) = temporary_path();
        let storage = Storage::open(&path, 30).expect("open");

        assert!(!storage.is_read_only());
        assert!(storage.devices().expect("devices").is_empty());
        assert!(storage.handle().is_some());
    }

    #[test]
    fn recovers_from_a_corrupt_database_file() {
        let (_directory, path) = temporary_path();
        fs::write(&path, b"this is not a sqlite database").expect("write garbage");

        let storage = Storage::open(&path, 30).expect("recover");

        assert!(storage.devices().expect("devices").is_empty());

        let backups: Vec<_> = fs::read_dir(path.parent().expect("parent"))
            .expect("read dir")
            .filter_map(Result::ok)
            .filter(|entry| entry.file_name().to_string_lossy().contains(".corrupt."))
            .collect();
        assert!(!backups.is_empty());
    }

    #[test]
    fn newer_schema_opens_read_only() {
        let (_directory, path) = temporary_path();
        {
            let connection = Connection::open(&path).expect("open");
            connection
                .pragma_update(None, "user_version", 99)
                .expect("version");
        }

        let storage = Storage::open(&path, 30).expect("open");

        assert!(storage.is_read_only());
        assert!(storage.handle().is_none());
    }
}
