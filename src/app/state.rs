use crate::{core::device::Device, platform::ThemeMode};

/// UI-facing application state.
///
/// The device list is replaced by snapshots published by discovery.
pub struct AppState {
    pub devices: Vec<Device>,
    pub theme: ThemeMode,
}

impl AppState {
    #[must_use]
    pub fn new(theme: ThemeMode, devices: Vec<Device>) -> Self {
        Self { devices, theme }
    }
}
