//! Schema migrations keyed by `PRAGMA user_version`.

use std::{fs, path::Path};

use rusqlite::Connection;

use super::{StorageError, schema};

/// Result of running the migration step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MigrationOutcome {
    /// A new database was created at the current version.
    Created,
    /// The database already had the current version.
    UpToDate,
    /// The database was upgraded from an older version.
    Migrated { from: u32, to: u32 },
    /// The database was written by a newer build; it must be opened read-only.
    NewerSchema { current: u32, supported: u32 },
}

/// Applies pending migrations to `connection`.
///
/// # Errors
///
/// Returns a storage error when the version cannot be read, the schema cannot
/// be created, or a migration transaction fails.
pub fn run(connection: &mut Connection, path: &Path) -> Result<MigrationOutcome, StorageError> {
    let current: u32 = connection.pragma_query_value(None, "user_version", |row| row.get(0))?;

    if current > schema::SCHEMA_VERSION {
        return Ok(MigrationOutcome::NewerSchema {
            current,
            supported: schema::SCHEMA_VERSION,
        });
    }

    if current == 0 {
        let transaction = connection.transaction()?;
        transaction.execute_batch(schema::DDL_V1)?;
        transaction.pragma_update(None, "user_version", schema::SCHEMA_VERSION)?;
        transaction.commit()?;
        return Ok(MigrationOutcome::Created);
    }

    if current < schema::SCHEMA_VERSION {
        backup(connection, path, current)?;
        let transaction = connection.transaction()?;
        // Version 1 is the baseline, so only future versions add steps here.
        transaction.pragma_update(None, "user_version", schema::SCHEMA_VERSION)?;
        transaction.commit()?;
        return Ok(MigrationOutcome::Migrated {
            from: current,
            to: schema::SCHEMA_VERSION,
        });
    }

    Ok(MigrationOutcome::UpToDate)
}

fn backup(connection: &Connection, path: &Path, version: u32) -> Result<(), StorageError> {
    if !path.exists() {
        return Ok(());
    }

    connection.execute_batch("PRAGMA wal_checkpoint(FULL);")?;
    let backup = path.with_file_name(format!(
        "{}.bak.v{version}",
        path.file_name()
            .map_or_else(|| "wdm.db".into(), |name| name.to_string_lossy())
    ));
    fs::copy(path, &backup)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use tempfile::TempDir;

    use super::*;

    fn temporary_database() -> (TempDir, std::path::PathBuf) {
        let directory = tempfile::tempdir().expect("temp dir");
        let path = directory.path().join("wdm.db");
        (directory, path)
    }

    #[test]
    fn creates_schema_for_an_empty_database() {
        let (_directory, path) = temporary_database();
        let mut connection = Connection::open(&path).expect("open");

        let outcome = run(&mut connection, &path).expect("migrate");
        assert_eq!(outcome, MigrationOutcome::Created);

        let version: u32 = connection
            .pragma_query_value(None, "user_version", |row| row.get(0))
            .expect("version");
        assert_eq!(version, schema::SCHEMA_VERSION);
    }

    #[test]
    fn second_run_is_idempotent() {
        let (_directory, path) = temporary_database();
        let mut connection = Connection::open(&path).expect("open");
        run(&mut connection, &path).expect("first");

        let outcome = run(&mut connection, &path).expect("second");
        assert_eq!(outcome, MigrationOutcome::UpToDate);
    }

    #[test]
    fn newer_schema_is_reported_without_touching_data() {
        let (_directory, path) = temporary_database();
        let mut connection = Connection::open(&path).expect("open");
        connection
            .pragma_update(None, "user_version", 99)
            .expect("write version");

        let outcome = run(&mut connection, &path).expect("migrate");
        assert_eq!(
            outcome,
            MigrationOutcome::NewerSchema {
                current: 99,
                supported: schema::SCHEMA_VERSION,
            }
        );

        let version: u32 = connection
            .pragma_query_value(None, "user_version", |row| row.get(0))
            .expect("version");
        assert_eq!(version, 99);
    }
}
