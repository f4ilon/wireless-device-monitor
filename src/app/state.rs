use std::collections::HashMap;

use eframe::egui::Color32;

use crate::{
    config::ThemePreference,
    core::{
        battery::{BatterySlot, BatteryState},
        connection::ConnectionState,
        device::{Device, DeviceCategory, DeviceId},
    },
    platform::ThemeMode,
    storage::repository::NotificationStateRow,
};

/// Quick filter above the device list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DeviceFilter {
    #[default]
    All,
    Connected,
    Sleeping,
    NoData,
}

/// Which page is visible in the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Page {
    #[default]
    Dashboard,
    Settings,
}

impl DeviceFilter {
    fn matches(self, device: &Device) -> bool {
        match self {
            Self::All => true,
            Self::Connected => device.connection == ConnectionState::Connected,
            Self::Sleeping => device.connection == ConnectionState::Sleeping,
            Self::NoData => matches!(
                device.battery,
                BatteryState::Unsupported | BatteryState::Unknown
            ),
        }
    }
}

/// Counts shown in the header summary.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Summary {
    pub total: usize,
    pub connected: usize,
    pub sleeping: usize,
    pub no_data: usize,
    pub hidden: usize,
}

/// UI-facing application state.
///
/// The device list is replaced by snapshots published by discovery.
pub struct AppState {
    pub devices: Vec<Device>,
    pub theme: ThemeMode,
    pub theme_preference: ThemePreference,
    pub accent: Color32,
    pub high_contrast: bool,
    pub filter: DeviceFilter,
    pub page: Page,
    pub low_battery_threshold: u8,
    /// Receivers with paired devices are hidden from the list by default.
    pub show_receivers: bool,
    /// Devices hidden by the user are listed in settings and can be shown here.
    pub show_hidden: bool,
    /// Closing the window hides it to the tray instead of exiting.
    pub close_to_tray: bool,
    /// Run at user sign-in (explicit consent only).
    pub start_with_windows: bool,
    /// Persisted notification hysteresis states are loaded from the database.
    pub alerts_loaded: bool,
    /// Last known hysteresis state per device and slot.
    pub alert_states: HashMap<(DeviceId, BatterySlot), NotificationStateRow>,
}

impl AppState {
    #[allow(clippy::too_many_arguments)]
    #[must_use]
    pub fn new(
        theme: ThemeMode,
        theme_preference: ThemePreference,
        accent: Color32,
        high_contrast: bool,
        low_battery_threshold: u8,
        close_to_tray: bool,
        start_with_windows: bool,
        devices: Vec<Device>,
    ) -> Self {
        Self {
            devices,
            theme,
            theme_preference,
            accent,
            high_contrast,
            filter: DeviceFilter::default(),
            page: Page::default(),
            low_battery_threshold,
            show_receivers: false,
            show_hidden: false,
            close_to_tray,
            start_with_windows,
            alerts_loaded: false,
            alert_states: HashMap::new(),
        }
    }

    /// Returns devices for the list: filter applied, hidden devices and
    /// receiver dongles excluded, connected devices first.
    #[must_use]
    pub fn visible_devices(&self) -> Vec<&Device> {
        let mut devices: Vec<&Device> = self
            .devices
            .iter()
            .filter(|device| self.show_hidden || !device.is_hidden)
            .filter(|device| !self.is_hidden_receiver(device))
            .filter(|device| self.filter.matches(device))
            .collect();
        devices.sort_by(|left, right| {
            connection_rank(left)
                .cmp(&connection_rank(right))
                .then_with(|| {
                    left.display_name()
                        .to_lowercase()
                        .cmp(&right.display_name().to_lowercase())
                })
        });
        devices
    }

    /// True when a receiver node should not be shown because its paired
    /// devices are already listed.
    #[must_use]
    pub fn is_hidden_receiver(&self, device: &Device) -> bool {
        if device.category != DeviceCategory::Receiver || self.show_receivers {
            return false;
        }
        self.devices
            .iter()
            .any(|child| child.parent_receiver.as_ref() == Some(&device.id))
    }

    /// Counts over the logical devices (hidden devices excluded).
    #[must_use]
    pub fn summary(&self) -> Summary {
        let mut summary = Summary::default();
        for device in self.devices.iter().filter(|device| !device.is_hidden) {
            if self.is_hidden_receiver(device) {
                continue;
            }
            summary.total += 1;
            match device.connection {
                ConnectionState::Connected => summary.connected += 1,
                ConnectionState::Sleeping => summary.sleeping += 1,
                _ => {}
            }
            if matches!(
                device.battery,
                BatteryState::Unsupported | BatteryState::Unknown
            ) {
                summary.no_data += 1;
            }
        }
        summary.hidden = self
            .devices
            .iter()
            .filter(|device| device.is_hidden)
            .count();
        summary
    }

    /// Hidden devices listed in settings.
    #[must_use]
    pub fn hidden_devices(&self) -> Vec<&Device> {
        self.devices
            .iter()
            .filter(|device| device.is_hidden)
            .collect()
    }
}

const fn connection_rank(device: &Device) -> u8 {
    match device.connection {
        ConnectionState::Connected => 0,
        ConnectionState::Sleeping => 1,
        ConnectionState::Paired => 2,
        ConnectionState::Unknown => 3,
        ConnectionState::Disconnected => 4,
    }
}

#[cfg(test)]
mod tests {
    use std::time::SystemTime;

    use crate::core::{
        battery::{BatteryReading, BatteryState, Confidence},
        device::{DeviceId, ProviderId, Transport},
    };

    use super::*;

    fn device(
        id: &str,
        name: &str,
        category: DeviceCategory,
        connection: ConnectionState,
        battery: BatteryState,
    ) -> Device {
        Device {
            id: DeviceId::new(id),
            name: name.to_owned(),
            custom_name: None,
            is_hidden: false,
            is_favorite: false,
            low_battery_threshold: None,
            vendor: None,
            model: None,
            category,
            active_transport: Transport::UsbReceiver24Ghz,
            known_transports: vec![Transport::UsbReceiver24Ghz],
            parent_receiver: None,
            connection,
            battery,
            last_seen: SystemTime::now(),
            sources: vec![ProviderId::new("usb_hid")],
        }
    }

    fn known(percent: u8) -> BatteryState {
        BatteryState::Known {
            primary: BatteryReading::new(
                percent,
                None,
                SystemTime::now(),
                Confidence::High,
                ProviderId::new("usb_hid"),
            )
            .expect("reading"),
            slots: Default::default(),
            is_stale: false,
        }
    }

    fn state(devices: Vec<Device>) -> AppState {
        AppState::new(
            ThemeMode::Dark,
            ThemePreference::System,
            Color32::WHITE,
            false,
            20,
            true,
            false,
            devices,
        )
    }

    #[test]
    fn hides_receiver_dongles_that_have_children() {
        let mut receiver = device(
            "receiver",
            "2.4G Wireless Receiver",
            DeviceCategory::Receiver,
            ConnectionState::Connected,
            BatteryState::Unsupported,
        );
        let mut mouse = device(
            "mouse",
            "Lunacy",
            DeviceCategory::Mouse,
            ConnectionState::Connected,
            known(10),
        );
        mouse.parent_receiver = Some(receiver.id.clone());
        receiver.id = DeviceId::new("receiver");

        let mut state = state(vec![receiver, mouse]);
        let visible = state.visible_devices();
        assert_eq!(visible.len(), 1);
        assert_eq!(visible[0].name, "Lunacy");

        state.show_receivers = true;
        assert_eq!(state.visible_devices().len(), 2);
    }

    #[test]
    fn filters_connected_and_sleeping() {
        let devices = vec![
            device(
                "a",
                "Mouse",
                DeviceCategory::Mouse,
                ConnectionState::Connected,
                known(80),
            ),
            device(
                "b",
                "Keyboard",
                DeviceCategory::Keyboard,
                ConnectionState::Sleeping,
                known(60),
            ),
            device(
                "c",
                "Headset",
                DeviceCategory::Headset,
                ConnectionState::Paired,
                BatteryState::Unsupported,
            ),
        ];
        let mut state = state(devices);

        state.filter = DeviceFilter::Connected;
        assert_eq!(state.visible_devices().len(), 1);
        state.filter = DeviceFilter::Sleeping;
        assert_eq!(state.visible_devices().len(), 1);
        state.filter = DeviceFilter::NoData;
        assert_eq!(state.visible_devices().len(), 1);
        state.filter = DeviceFilter::All;
        assert_eq!(state.visible_devices().len(), 3);
    }

    #[test]
    fn summary_counts_states_and_missing_battery() {
        let devices = vec![
            device(
                "a",
                "Mouse",
                DeviceCategory::Mouse,
                ConnectionState::Connected,
                known(80),
            ),
            device(
                "b",
                "Keyboard",
                DeviceCategory::Keyboard,
                ConnectionState::Sleeping,
                BatteryState::Unknown,
            ),
        ];
        let state = state(devices);
        let summary = state.summary();
        assert_eq!(summary.total, 2);
        assert_eq!(summary.connected, 1);
        assert_eq!(summary.sleeping, 1);
        assert_eq!(summary.no_data, 1);
    }

    #[test]
    fn hidden_devices_are_filtered_and_listed() {
        let mut hidden = device(
            "hidden",
            "Old mouse",
            DeviceCategory::Mouse,
            ConnectionState::Disconnected,
            BatteryState::Unsupported,
        );
        hidden.is_hidden = true;
        let visible = device(
            "visible",
            "New mouse",
            DeviceCategory::Mouse,
            ConnectionState::Connected,
            known(90),
        );
        let mut state = state(vec![hidden, visible]);

        assert_eq!(state.visible_devices().len(), 1);
        assert_eq!(state.summary().hidden, 1);
        assert_eq!(state.hidden_devices().len(), 1);

        state.show_hidden = true;
        assert_eq!(state.visible_devices().len(), 2);
    }

    #[test]
    fn connected_devices_sort_first() {
        let devices = vec![
            device(
                "z",
                "Zeta",
                DeviceCategory::Mouse,
                ConnectionState::Disconnected,
                BatteryState::Unsupported,
            ),
            device(
                "a",
                "Alpha",
                DeviceCategory::Mouse,
                ConnectionState::Connected,
                known(50),
            ),
        ];
        let state = state(devices);
        let visible = state.visible_devices();
        assert_eq!(visible[0].name, "Alpha");
    }
}
