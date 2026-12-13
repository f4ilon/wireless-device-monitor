use thiserror::Error;

use super::device::{DeviceCategory, DeviceId, ProviderId, Transport};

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

impl HardwareKey {
    /// SQLite `device_aliases.key_type` value.
    #[must_use]
    pub const fn key_type(&self) -> &'static str {
        match self {
            Self::WindowsContainerId(_) => "container_id",
            Self::BluetoothMac(_) => "bt_mac",
            Self::UsbVidPidSerial { .. } => "usb_vid_pid_serial",
            Self::ReceiverChild { .. } => "receiver_slot",
            Self::InterfacePath(_) => "hid_interface",
        }
    }

    /// Canonical, lowercase SQLite `device_aliases.key_value`.
    #[must_use]
    pub fn key_value(&self) -> String {
        match self {
            Self::WindowsContainerId(value) => value.trim().to_lowercase(),
            Self::BluetoothMac(value) => normalize_bluetooth_mac(value),
            Self::UsbVidPidSerial { vid, pid, serial } => {
                format!("{vid:04x}:{pid:04x}:{}", serial.trim().to_lowercase())
            }
            Self::ReceiverChild { receiver_key, slot } => {
                format!("{}#{slot}", receiver_key.trim().to_lowercase())
            }
            Self::InterfacePath(value) => value.trim().to_lowercase(),
        }
    }

    /// USB identifiers carried by this key, when present.
    #[must_use]
    pub const fn vid_pid(&self) -> Option<(u16, u16)> {
        match self {
            Self::UsbVidPidSerial { vid, pid, .. } => Some((*vid, *pid)),
            _ => None,
        }
    }

    /// Receiver slot carried by this key, when present.
    #[must_use]
    pub const fn receiver_slot(&self) -> Option<u8> {
        match self {
            Self::ReceiverChild { slot, .. } => Some(*slot),
            _ => None,
        }
    }
}

/// Canonical Bluetooth address form used by storage and identity lookups.
///
/// Windows PnP instance IDs carry the address without separators, while
/// `btleplug` reports it as `aa:bb:cc:dd:ee:ff`. Both must compare equal so a
/// device discovered through PnP and BLE resolves to the same `DeviceId`.
#[must_use]
pub fn normalize_bluetooth_mac(value: &str) -> String {
    value
        .chars()
        .filter(|unit| *unit != ':' && *unit != '-' && !unit.is_whitespace())
        .flat_map(char::to_lowercase)
        .collect()
}

/// Result of resolving endpoint keys to one logical device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceMatch {
    pub device_id: DeviceId,
    pub matched_keys: usize,
}

/// Minimal device description used when a new logical device is created.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceProfile {
    pub canonical_name: String,
    pub vendor: Option<String>,
    pub model: Option<String>,
    pub category: DeviceCategory,
    pub transport: Transport,
    /// Provider that observed this endpoint.
    pub provider: ProviderId,
}

impl DeviceProfile {
    #[must_use]
    pub fn new(canonical_name: impl Into<String>, category: DeviceCategory) -> Self {
        Self {
            canonical_name: canonical_name.into(),
            vendor: None,
            model: None,
            category,
            transport: Transport::Unknown,
            provider: ProviderId::new("unknown"),
        }
    }

    #[must_use]
    pub fn with_provider(mut self, provider: impl Into<ProviderId>) -> Self {
        self.provider = provider.into();
        self
    }
}

/// Persistence operations required by [`IdentityResolver`].
///
/// Implementations are provided by the storage layer; keeping this a trait
/// lets the resolver be tested without a database.
pub trait IdentityStore {
    /// Returns devices already bound to any of `keys`, oldest first.
    ///
    /// The order matters: when keys belong to several devices, the resolver
    /// merges them into the first (oldest) one.
    fn lookup(&self, keys: &[HardwareKey]) -> Result<Vec<DeviceId>, IdentityError>;

    /// Creates a new logical device and returns its identifier.
    fn create(&mut self, profile: &DeviceProfile) -> Result<DeviceId, IdentityError>;

    /// Binds `keys` to `device`, ignoring keys already owned by it.
    fn attach(
        &mut self,
        device: &DeviceId,
        keys: &[HardwareKey],
        profile: &DeviceProfile,
    ) -> Result<(), IdentityError>;

    /// Moves all aliases, battery data, and children from `from` into `into`.
    fn merge(&mut self, from: &DeviceId, into: &DeviceId) -> Result<(), IdentityError>;
}

/// Correlates transport endpoints with one stable logical device.
pub struct IdentityResolver<S: IdentityStore> {
    store: S,
}

impl<S: IdentityStore> IdentityResolver<S> {
    #[must_use]
    pub fn new(store: S) -> Self {
        Self { store }
    }

    #[must_use]
    pub fn store(&self) -> &S {
        &self.store
    }

    #[must_use]
    pub fn into_store(self) -> S {
        self.store
    }

    /// Resolves `keys` to an existing device or creates a new one.
    ///
    /// When the keys belong to several devices (for example, a mouse was
    /// paired via a dongle before its BLE endpoint was seen), the devices are
    /// merged into the oldest one and all keys are bound to it.
    ///
    /// # Errors
    ///
    /// Returns [`IdentityError::NoKeys`] when the provider supplied no
    /// persistent hardware keys.
    pub fn resolve(
        &mut self,
        profile: &DeviceProfile,
        keys: &[HardwareKey],
    ) -> Result<DeviceId, IdentityError> {
        if keys.is_empty() {
            return Err(IdentityError::NoKeys);
        }

        let mut matches = self.store.lookup(keys)?;
        let mut seen = std::collections::HashSet::new();
        matches.retain(|device_id| seen.insert(device_id.clone()));

        let device_id = match matches.len() {
            0 => {
                let device_id = self.store.create(profile)?;
                self.store.attach(&device_id, keys, profile)?;
                return Ok(device_id);
            }
            1 => matches.remove(0),
            _ => {
                let target = matches.remove(0);
                for source in matches {
                    self.store.merge(&source, &target)?;
                }
                target
            }
        };

        self.store.attach(&device_id, keys, profile)?;
        Ok(device_id)
    }

    /// Performs a manual device merge requested by the user.
    ///
    /// # Errors
    ///
    /// Propagates storage errors.
    pub fn merge(&mut self, from: &DeviceId, into: &DeviceId) -> Result<(), IdentityError> {
        self.store.merge(from, into)
    }
}

/// Errors produced during identity resolution.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum IdentityError {
    #[error("provider supplied no persistent hardware keys")]
    NoKeys,
    #[error("identity store error: {0}")]
    Store(String),
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;

    #[derive(Default)]
    struct FakeStore {
        aliases: HashMap<HardwareKey, DeviceId>,
        devices: Vec<DeviceId>,
        merges: Vec<(DeviceId, DeviceId)>,
    }

    impl FakeStore {
        fn device(&mut self) -> DeviceId {
            let id = DeviceId::new(format!("device-{}", self.devices.len()));
            self.devices.push(id.clone());
            id
        }
    }

    impl IdentityStore for FakeStore {
        fn lookup(&self, keys: &[HardwareKey]) -> Result<Vec<DeviceId>, IdentityError> {
            Ok(keys
                .iter()
                .filter_map(|key| self.aliases.get(key).cloned())
                .collect())
        }

        fn create(&mut self, _profile: &DeviceProfile) -> Result<DeviceId, IdentityError> {
            Ok(self.device())
        }

        fn attach(
            &mut self,
            device: &DeviceId,
            keys: &[HardwareKey],
            _profile: &DeviceProfile,
        ) -> Result<(), IdentityError> {
            for key in keys {
                self.aliases.insert(key.clone(), device.clone());
            }
            Ok(())
        }

        fn merge(&mut self, from: &DeviceId, into: &DeviceId) -> Result<(), IdentityError> {
            self.merges.push((from.clone(), into.clone()));
            for device in self.aliases.values_mut() {
                if device == from {
                    *device = into.clone();
                }
            }
            Ok(())
        }
    }

    fn profile() -> DeviceProfile {
        DeviceProfile::new("Test mouse", DeviceCategory::Mouse)
    }

    fn container(value: &str) -> HardwareKey {
        HardwareKey::WindowsContainerId(value.to_owned())
    }

    #[test]
    fn creates_a_device_for_new_keys() {
        let mut resolver = IdentityResolver::new(FakeStore::default());
        let id = resolver
            .resolve(&profile(), &[container("abc")])
            .expect("resolve");
        assert_eq!(id.as_str(), "device-0");
    }

    #[test]
    fn reuses_a_device_for_a_known_key() {
        let mut resolver = IdentityResolver::new(FakeStore::default());
        let first = resolver
            .resolve(&profile(), &[container("abc")])
            .expect("first");
        let second = resolver
            .resolve(&profile(), &[container("abc")])
            .expect("second");
        assert_eq!(first, second);
    }

    #[test]
    fn binds_additional_transport_keys() {
        let mut resolver = IdentityResolver::new(FakeStore::default());
        let first = resolver
            .resolve(&profile(), &[container("abc")])
            .expect("first");
        let second = resolver
            .resolve(
                &profile(),
                &[container("abc"), HardwareKey::BluetoothMac("AA:BB".into())],
            )
            .expect("second");
        assert_eq!(first, second);
        assert_eq!(resolver.store().aliases.len(), 2);
    }

    #[test]
    fn merges_devices_discovered_through_different_transports() {
        let mut resolver = IdentityResolver::new(FakeStore::default());
        resolver
            .resolve(&profile(), &[container("ble")])
            .expect("ble");
        resolver
            .resolve(&profile(), &[container("dongle")])
            .expect("dongle");

        let merged = resolver
            .resolve(&profile(), &[container("ble"), container("dongle")])
            .expect("merge");

        assert_eq!(merged.as_str(), "device-0");
        assert_eq!(resolver.store().merges.len(), 1);
        assert_eq!(resolver.store().aliases.len(), 2);
        assert!(
            resolver
                .store()
                .aliases
                .values()
                .all(|device| device == &merged)
        );
    }

    #[test]
    fn rejects_endpoints_without_hardware_keys() {
        let mut resolver = IdentityResolver::new(FakeStore::default());
        assert_eq!(
            resolver.resolve(&profile(), &[]),
            Err(IdentityError::NoKeys)
        );
    }

    #[test]
    fn bluetooth_macs_are_canonicalized_across_providers() {
        assert_eq!(
            HardwareKey::BluetoothMac("AA:BB:CC:DD:EE:FF".into()).key_value(),
            "aabbccddeeff"
        );
        assert_eq!(
            HardwareKey::BluetoothMac("aabbccddeeff".into()).key_value(),
            "aabbccddeeff"
        );
        assert_eq!(
            HardwareKey::BluetoothMac("AA-BB-CC-DD-EE-FF".into()).key_value(),
            "aabbccddeeff"
        );
    }

    #[test]
    fn hardware_keys_have_stable_storage_representation() {
        let key = HardwareKey::UsbVidPidSerial {
            vid: 0x046D,
            pid: 0xC548,
            serial: "ABC".into(),
        };
        assert_eq!(key.key_type(), "usb_vid_pid_serial");
        assert_eq!(key.key_value(), "046d:c548:abc");
        assert_eq!(key.vid_pid(), Some((0x046D, 0xC548)));
        assert_eq!(key.receiver_slot(), None);

        let receiver = HardwareKey::ReceiverChild {
            receiver_key: "Path".into(),
            slot: 2,
        };
        assert_eq!(receiver.key_type(), "receiver_slot");
        assert_eq!(receiver.key_value(), "path#2");
        assert_eq!(receiver.receiver_slot(), Some(2));
    }
}
