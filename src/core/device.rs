use std::{fmt, time::SystemTime};

use super::{battery::BatteryState, connection::ConnectionState};

/// Stable identity of one logical device across transports and sessions.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct DeviceId(String);

impl DeviceId {
    #[must_use]
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for DeviceId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl From<&str> for DeviceId {
    fn from(value: &str) -> Self {
        Self::new(value)
    }
}

/// Identifier of the subsystem that produced a device snapshot or reading.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ProviderId(String);

impl ProviderId {
    #[must_use]
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ProviderId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl From<&str> for ProviderId {
    fn from(value: &str) -> Self {
        Self::new(value)
    }
}

/// User-facing category used for icons, filters, and device-card layout.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum DeviceCategory {
    Mouse,
    Keyboard,
    Headset,
    Earbuds,
    Gamepad,
    Stylus,
    Speaker,
    Receiver,
    #[default]
    Other,
}

impl DeviceCategory {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Mouse => "mouse",
            Self::Keyboard => "keyboard",
            Self::Headset => "headset",
            Self::Earbuds => "earbuds",
            Self::Gamepad => "gamepad",
            Self::Stylus => "stylus",
            Self::Speaker => "speaker",
            Self::Receiver => "receiver",
            Self::Other => "other",
        }
    }

    /// Parses a value stored in SQLite.
    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "mouse" => Some(Self::Mouse),
            "keyboard" => Some(Self::Keyboard),
            "headset" => Some(Self::Headset),
            "earbuds" => Some(Self::Earbuds),
            "gamepad" => Some(Self::Gamepad),
            "stylus" => Some(Self::Stylus),
            "speaker" => Some(Self::Speaker),
            "receiver" => Some(Self::Receiver),
            "other" => Some(Self::Other),
            _ => None,
        }
    }
}

/// Physical transport that currently carries the device connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Transport {
    BluetoothClassic,
    Ble,
    UsbHid,
    UsbReceiver24Ghz,
    Wifi,
    #[default]
    Unknown,
}

impl Transport {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::BluetoothClassic => "bt_classic",
            Self::Ble => "ble",
            Self::UsbHid => "usb_hid",
            Self::UsbReceiver24Ghz => "usb_receiver_24ghz",
            Self::Wifi => "wifi",
            Self::Unknown => "unknown",
        }
    }

    /// Parses a value stored in SQLite.
    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "bt_classic" => Some(Self::BluetoothClassic),
            "ble" => Some(Self::Ble),
            "usb_hid" => Some(Self::UsbHid),
            "usb_receiver_24ghz" => Some(Self::UsbReceiver24Ghz),
            "wifi" => Some(Self::Wifi),
            "unknown" => Some(Self::Unknown),
            _ => None,
        }
    }
}

/// Aggregated view of one logical device.
#[derive(Debug, Clone)]
pub struct Device {
    pub id: DeviceId,
    pub name: String,
    pub custom_name: Option<String>,
    pub is_hidden: bool,
    /// Show this device as its own battery icon in the system tray.
    pub is_favorite: bool,
    /// Per-device low-battery threshold override (`None` uses the global one).
    pub low_battery_threshold: Option<u8>,
    pub vendor: Option<String>,
    pub model: Option<String>,
    pub category: DeviceCategory,
    pub active_transport: Transport,
    pub known_transports: Vec<Transport>,
    pub parent_receiver: Option<DeviceId>,
    pub connection: ConnectionState,
    pub battery: BatteryState,
    pub last_seen: SystemTime,
    pub sources: Vec<ProviderId>,
}

impl Device {
    /// Returns the user-defined name when present, otherwise the system name.
    #[must_use]
    pub fn display_name(&self) -> &str {
        self.custom_name.as_deref().unwrap_or(&self.name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn category_and_transport_strings_match_storage_values() {
        assert_eq!(DeviceCategory::Mouse.as_str(), "mouse");
        assert_eq!(DeviceCategory::Receiver.as_str(), "receiver");
        assert_eq!(Transport::Ble.as_str(), "ble");
        assert_eq!(Transport::UsbReceiver24Ghz.as_str(), "usb_receiver_24ghz");
    }

    #[test]
    fn display_name_prefers_custom_name() {
        let device = Device {
            id: DeviceId::from("device-1"),
            name: "System name".to_owned(),
            custom_name: Some("My mouse".to_owned()),
            is_hidden: false,
            is_favorite: false,
            low_battery_threshold: None,
            vendor: None,
            model: None,
            category: DeviceCategory::Mouse,
            active_transport: Transport::Ble,
            known_transports: vec![Transport::Ble],
            parent_receiver: None,
            connection: ConnectionState::Connected,
            battery: BatteryState::Unknown,
            last_seen: SystemTime::now(),
            sources: vec![ProviderId::from("test")],
        };

        assert_eq!(device.display_name(), "My mouse");
    }
}
