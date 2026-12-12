use crate::{core::device::Device, platform::ThemeMode};

/// UI-facing application state.
///
/// Later stages replace the empty device list with a snapshot produced by the
/// discovery core.
pub struct AppState {
    pub devices: Vec<Device>,
    pub theme: ThemeMode,
}

impl AppState {
    #[must_use]
    pub fn new(theme: ThemeMode) -> Self {
        Self {
            devices: Vec::new(),
            theme,
        }
    }
}
