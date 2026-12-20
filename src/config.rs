use std::{
    fs,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};
use thiserror::Error;
use tracing::{info, warn};

/// Version of the `config.json` schema understood by this build.
pub const CURRENT_SCHEMA_VERSION: u32 = 2;

const DEFAULT_POLL_INTERVAL_SECS: u64 = 300;
const DEFAULT_LOW_BATTERY_THRESHOLD: u8 = 20;
const DEFAULT_HISTORY_RETENTION_DAYS: u16 = 30;

const MIN_POLL_INTERVAL_SECS: u64 = 5 * 60;
const MAX_POLL_INTERVAL_SECS: u64 = 15 * 60;
const MIN_RETENTION_DAYS: u16 = 7;
const MAX_RETENTION_DAYS: u16 = 90;

/// Preferred UI theme.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ThemePreference {
    /// Follow the Windows setting.
    #[default]
    System,
    Light,
    Dark,
}

/// User configuration stored in `%APPDATA%\WDM\config.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// Version of the file format, used for forward-compatible migrations.
    pub schema_version: u32,
    /// Fallback polling interval for providers without push events.
    pub poll_interval_secs: u64,
    /// Default low-battery threshold in percent (1..=99).
    pub low_battery_threshold: u8,
    /// How many days of battery history to keep (7..=90).
    pub history_retention_days: u16,
    /// Start the application at user sign-in.
    pub start_with_windows: bool,
    /// Closing the window hides it to the tray instead of exiting.
    pub close_to_tray: bool,
    /// UI theme preference.
    pub theme: ThemePreference,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            schema_version: CURRENT_SCHEMA_VERSION,
            poll_interval_secs: DEFAULT_POLL_INTERVAL_SECS,
            low_battery_threshold: DEFAULT_LOW_BATTERY_THRESHOLD,
            history_retention_days: DEFAULT_HISTORY_RETENTION_DAYS,
            start_with_windows: false,
            close_to_tray: true,
            theme: ThemePreference::default(),
        }
    }
}

impl Config {
    /// Clamps user-editable values to supported ranges and stamps the schema version.
    #[must_use]
    pub fn sanitized(mut self) -> Self {
        self.schema_version = CURRENT_SCHEMA_VERSION;
        self.poll_interval_secs = self
            .poll_interval_secs
            .clamp(MIN_POLL_INTERVAL_SECS, MAX_POLL_INTERVAL_SECS);
        self.low_battery_threshold = self.low_battery_threshold.clamp(1, 99);
        self.history_retention_days = self
            .history_retention_days
            .clamp(MIN_RETENTION_DAYS, MAX_RETENTION_DAYS);
        self
    }
}

/// Outcome of reading `config.json`.
#[derive(Debug)]
pub enum LoadOutcome {
    /// No file existed yet; defaults were returned.
    Missing(Config),
    /// The file was read successfully.
    Loaded(Config),
}

/// Errors produced while reading or writing the configuration file.
#[derive(Debug, Error)]
pub enum ConfigError {
    #[error("failed to read config: {0}")]
    Io(#[from] std::io::Error),
    #[error("failed to parse config: {0}")]
    Parse(#[from] serde_json::Error),
}

/// Reads the configuration file without creating or repairing it.
///
/// # Errors
///
/// Returns an error when the file cannot be read or contains invalid JSON.
pub fn load(path: &Path) -> Result<LoadOutcome, ConfigError> {
    if !path.exists() {
        return Ok(LoadOutcome::Missing(Config::default()));
    }

    let text = fs::read_to_string(path)?;
    let config: Config = serde_json::from_str(&text)?;
    let original_version = config.schema_version;
    let config = config.sanitized();
    if original_version != CURRENT_SCHEMA_VERSION {
        info!(
            version = original_version,
            supported = CURRENT_SCHEMA_VERSION,
            "config schema version normalized"
        );
    }
    Ok(LoadOutcome::Loaded(config))
}

/// Loads the configuration, recovering from a missing or corrupt file.
///
/// A corrupt file is renamed to `config.json.corrupt.<timestamp>` and replaced
/// with defaults so that startup is never blocked by user configuration.
#[must_use]
pub fn load_or_default(path: &Path) -> Config {
    match load(path) {
        Ok(LoadOutcome::Loaded(config)) => config,
        Ok(LoadOutcome::Missing(config)) => {
            if let Err(error) = save(path, &config) {
                warn!(%error, "failed to create the default config file");
            }
            config
        }
        Err(error) => {
            warn!(%error, path = %path.display(), "config is unreadable; using defaults");
            match quarantine(path) {
                Ok(backup) => {
                    warn!(backup = %backup.display(), "corrupt config moved aside");
                }
                Err(backup_error) => {
                    warn!(%backup_error, "failed to move the corrupt config aside");
                }
            }
            let config = Config::default();
            if let Err(save_error) = save(path, &config) {
                warn!(%save_error, "failed to write the default config file");
            }
            config
        }
    }
}

/// Writes the configuration atomically through a temporary file.
///
/// # Errors
///
/// Returns an error when the directory cannot be created or the file cannot be
/// written.
pub fn save(path: &Path, config: &Config) -> Result<(), ConfigError> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }

    let contents = serde_json::to_string_pretty(config)?;
    let temporary = temporary_path(path);
    fs::write(&temporary, contents)?;

    if path.exists() {
        // `rename` does not replace an existing file on Windows.
        fs::remove_file(path)?;
    }
    fs::rename(&temporary, path)?;
    Ok(())
}

fn temporary_path(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".tmp");
    PathBuf::from(name)
}

fn quarantine(path: &Path) -> Result<PathBuf, std::io::Error> {
    let timestamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_secs());
    let backup = PathBuf::from(format!("{}.corrupt.{timestamp}", path.display()));
    fs::rename(path, &backup)?;
    Ok(backup)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_path(name: &str) -> PathBuf {
        let directory =
            std::env::temp_dir().join(format!("wdm-config-test-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&directory);
        fs::create_dir_all(&directory).expect("test directory");
        directory.join("config.json")
    }

    #[test]
    fn defaults_are_valid() {
        let config = Config::default();
        assert_eq!(config.schema_version, CURRENT_SCHEMA_VERSION);
        assert_eq!(config.poll_interval_secs, 300);
        assert_eq!(config.low_battery_threshold, 20);
        assert_eq!(config.history_retention_days, 30);
        assert!(!config.start_with_windows);
        assert!(config.close_to_tray);
        assert_eq!(config.theme, ThemePreference::System);
    }

    #[test]
    fn roundtrip_through_file() {
        let path = test_path("roundtrip");
        let config = Config {
            poll_interval_secs: 600,
            low_battery_threshold: 15,
            ..Config::default()
        };

        save(&path, &config).expect("save");
        let loaded = load(&path).expect("load");

        let LoadOutcome::Loaded(loaded) = loaded else {
            panic!("expected an existing config");
        };
        assert_eq!(loaded, config);
    }

    #[test]
    fn missing_file_returns_defaults_and_is_created() {
        let path = test_path("missing");
        let config = load_or_default(&path);
        assert_eq!(config, Config::default());
        assert!(path.exists());
    }

    #[test]
    fn corrupt_file_is_quarantined_and_replaced() {
        let path = test_path("corrupt");
        fs::write(&path, "{ this is not json").expect("write corrupt file");

        let config = load_or_default(&path);

        assert_eq!(config, Config::default());
        assert!(load(&path).is_ok());
        let backups: Vec<_> = fs::read_dir(path.parent().expect("parent"))
            .expect("read dir")
            .filter_map(Result::ok)
            .filter(|entry| entry.file_name().to_string_lossy().contains(".corrupt."))
            .collect();
        assert_eq!(backups.len(), 1);
    }

    #[test]
    fn values_are_clamped_to_supported_ranges() {
        let config = Config {
            poll_interval_secs: 1,
            low_battery_threshold: 200,
            history_retention_days: 500,
            ..Config::default()
        }
        .sanitized();

        assert_eq!(config.poll_interval_secs, MIN_POLL_INTERVAL_SECS);
        assert_eq!(config.low_battery_threshold, 99);
        assert_eq!(config.history_retention_days, MAX_RETENTION_DAYS);
    }

    #[test]
    fn unknown_fields_are_ignored() {
        let path = test_path("unknown-fields");
        fs::write(
            &path,
            r#"{"schema_version":1,"poll_interval_secs":900,"future_flag":true}"#,
        )
        .expect("write config");

        let loaded = load(&path).expect("load");
        let LoadOutcome::Loaded(config) = loaded else {
            panic!("expected an existing config");
        };
        assert_eq!(config.poll_interval_secs, 900);
        assert_eq!(config.low_battery_threshold, 20);
        assert!(config.close_to_tray);
        assert!(!config.start_with_windows);
    }
}
