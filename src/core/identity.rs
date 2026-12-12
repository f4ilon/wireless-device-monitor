use super::device::{DeviceId, ProviderId};

/// Session-scoped key that a provider uses to address one endpoint.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct EndpointKey {
    pub provider: ProviderId,
    pub native_id: String,
}

impl EndpointKey {
    #[must_use]
    pub fn new(provider: impl Into<ProviderId>, native_id: impl Into<String>) -> Self {
        Self {
            provider: provider.into(),
            native_id: native_id.into(),
        }
    }
}

/// Persistent hardware trait used to correlate endpoints across transports.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum HardwareKey {
    WindowsContainerId(String),
    BluetoothMac(String),
    UsbVidPidSerial { vid: u16, pid: u16, serial: String },
    ReceiverChild { receiver_key: String, slot: u8 },
    InterfacePath(String),
}

/// Result of resolving endpoint keys to one logical device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceMatch {
    pub device_id: DeviceId,
    pub matched_keys: usize,
}
