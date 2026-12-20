pub mod autostart;
pub mod single_instance;
pub mod system_events;
pub mod theme;
pub mod window;

pub use theme::{ThemeMode, high_contrast, system_accent, system_theme, taskbar_uses_light_theme};
pub use window::{find_window, set_dark_title_bar};

#[cfg(not(windows))]
compile_error!("Wireless Device Monitor supports Windows only.");

pub mod paths {
    use std::path::PathBuf;

    /// Returns the per-user data directory used by the application.
    #[must_use]
    pub fn data_dir() -> PathBuf {
        std::env::var_os("LOCALAPPDATA")
            .map_or_else(std::env::temp_dir, PathBuf::from)
            .join("WDM")
    }

    /// Returns the directory containing rolling log files.
    #[must_use]
    pub fn log_dir() -> PathBuf {
        data_dir().join("logs")
    }

    /// Returns the directory for the local SQLite database.
    #[must_use]
    pub fn db_path() -> PathBuf {
        data_dir().join("wdm.db")
    }

    /// Returns the roaming directory for user configuration.
    #[must_use]
    pub fn config_dir() -> PathBuf {
        std::env::var_os("APPDATA")
            .map_or_else(data_dir, PathBuf::from)
            .join("WDM")
    }

    /// Returns the path of `config.json`.
    #[must_use]
    pub fn config_path() -> PathBuf {
        config_dir().join("config.json")
    }
}
