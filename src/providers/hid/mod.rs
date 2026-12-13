//! USB HID enumeration through hidapi.

use std::{
    collections::HashMap,
    sync::mpsc::{Receiver, RecvTimeoutError, Sender},
    time::Duration,
};

use hidapi::HidApi;
use thiserror::Error;
use tracing::debug;

use crate::{
    core::{
        connection::ConnectionState,
        device::{DeviceCategory, ProviderId, Transport},
        identity::{EndpointKey, HardwareKey},
    },
    providers::{
        Capabilities, EndpointSnapshot, ProviderCommand, ProviderError, ProviderEvent,
        ProviderWorker,
    },
};

pub const PROVIDER_ID: &str = "usb_hid";
const RESCAN_INTERVAL: Duration = Duration::from_secs(30);

/// Failure while enumerating HID devices.
#[derive(Debug, Error)]
pub enum HidError {
    #[error("hidapi error: {0}")]
    Hid(#[from] hidapi::HidError),
}

/// One HID collection as exposed by hidapi.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HidInterface {
    pub path: String,
    pub vendor_id: u16,
    pub product_id: u16,
    pub usage_page: u16,
    pub usage: u16,
    pub serial: Option<String>,
    pub manufacturer: Option<String>,
    pub product: Option<String>,
    pub container_id: Option<String>,
}

/// Blocking HID provider that reports physical devices, not raw collections.
pub struct HidProvider;

impl ProviderWorker for HidProvider {
    fn id(&self) -> ProviderId {
        ProviderId::new(PROVIDER_ID)
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities::default()
    }

    fn run(self: Box<Self>, commands: Receiver<ProviderCommand>, events: Sender<ProviderEvent>) {
        let mut paused = false;
        loop {
            let command = match commands.recv_timeout(RESCAN_INTERVAL) {
                Ok(command) => command,
                Err(RecvTimeoutError::Timeout) => {
                    if paused {
                        continue;
                    }
                    ProviderCommand::Enumerate
                }
                Err(RecvTimeoutError::Disconnected) => break,
            };

            match command {
                ProviderCommand::Enumerate => match enumerate() {
                    Ok(snapshots) => {
                        let _ = events.send(ProviderEvent::EndpointsDiscovered {
                            provider: ProviderId::new(PROVIDER_ID),
                            snapshots,
                        });
                    }
                    Err(error) => {
                        let _ = events.send(ProviderEvent::ProviderDiagnostic {
                            provider: ProviderId::new(PROVIDER_ID),
                            error: ProviderError::new(error.to_string()),
                        });
                    }
                },
                ProviderCommand::SystemResume => {
                    paused = false;
                    match enumerate() {
                        Ok(snapshots) => {
                            let _ = events.send(ProviderEvent::EndpointsDiscovered {
                                provider: ProviderId::new(PROVIDER_ID),
                                snapshots,
                            });
                        }
                        Err(error) => {
                            let _ = events.send(ProviderEvent::ProviderDiagnostic {
                                provider: ProviderId::new(PROVIDER_ID),
                                error: ProviderError::new(error.to_string()),
                            });
                        }
                    }
                }
                ProviderCommand::Suspend => paused = true,
                ProviderCommand::Refresh(_) => {
                    // Battery reads are implemented in the HID stage.
                }
                ProviderCommand::Shutdown => break,
            }
        }
    }
}

/// Enumerates HID interfaces and groups collections of one physical device.
///
/// # Errors
///
/// Returns an error when hidapi cannot initialize its device list.
pub fn enumerate() -> Result<Vec<EndpointSnapshot>, HidError> {
    let api = HidApi::new()?;
    let mut interfaces = Vec::new();

    for info in api.device_list() {
        let path = info.path().to_string_lossy().into_owned();
        if path.is_empty() {
            continue;
        }
        interfaces.push(HidInterface {
            container_id: crate::providers::windows::interface_container_id(&path),
            path,
            vendor_id: info.vendor_id(),
            product_id: info.product_id(),
            usage_page: info.usage_page(),
            usage: info.usage(),
            serial: info.serial_number().map(str::to_owned),
            manufacturer: info.manufacturer_string().map(str::to_owned),
            product: info.product_string().map(str::to_owned),
        });
    }

    let snapshots = group_interfaces(interfaces);
    debug!(count = snapshots.len(), "HID enumeration finished");
    Ok(snapshots)
}

/// Groups raw HID collections into one snapshot per physical device.
#[must_use]
pub fn group_interfaces(interfaces: Vec<HidInterface>) -> Vec<EndpointSnapshot> {
    struct Group {
        name: String,
        vendor: Option<String>,
        model: Option<String>,
        category: DeviceCategory,
        keys: Vec<HardwareKey>,
        representative_path: String,
    }

    let mut groups: HashMap<String, Group> = HashMap::new();

    for interface in interfaces {
        let key = interface.container_id.clone().unwrap_or_else(|| {
            let serial = interface
                .serial
                .as_deref()
                .filter(|value| !value.trim().is_empty())
                .unwrap_or(&interface.path);
            format!(
                "usb:{:04x}:{:04x}:{serial}",
                interface.vendor_id, interface.product_id
            )
        });

        let category = category_for_usage(interface.usage_page, interface.usage);
        let display_name = interface
            .product
            .as_deref()
            .filter(|value| !value.trim().is_empty())
            .map_or_else(
                || {
                    format!(
                        "HID {:04X}:{:04X}",
                        interface.vendor_id, interface.product_id
                    )
                },
                str::to_owned,
            );

        let group = groups.entry(key).or_insert_with(|| Group {
            name: display_name.clone(),
            vendor: interface.manufacturer.clone(),
            model: interface.product.clone(),
            category,
            keys: Vec::new(),
            representative_path: interface.path.clone(),
        });

        if name_score(&display_name) > name_score(&group.name) {
            group.name = display_name;
        }
        if group.vendor.is_none() {
            group.vendor = interface.manufacturer.clone();
        }
        if group.model.is_none() {
            group.model = interface.product.clone();
        }
        if category_priority(category) > category_priority(group.category) {
            group.category = category;
        }

        if let Some(container_id) = &interface.container_id {
            push_key(
                &mut group.keys,
                HardwareKey::WindowsContainerId(container_id.clone()),
            );
        }
        if let Some(serial) = interface
            .serial
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
        {
            push_key(
                &mut group.keys,
                HardwareKey::UsbVidPidSerial {
                    vid: interface.vendor_id,
                    pid: interface.product_id,
                    serial: serial.to_owned(),
                },
            );
        }
        push_key(
            &mut group.keys,
            HardwareKey::InterfacePath(interface.path.clone()),
        );
    }

    let mut snapshots: Vec<EndpointSnapshot> = groups
        .into_values()
        .map(|group| {
            let mut snapshot = EndpointSnapshot::new(
                EndpointKey::new(PROVIDER_ID, group.representative_path),
                group.name,
                group.category,
                Transport::UsbHid,
            );
            snapshot.vendor = group.vendor;
            snapshot.model = group.model;
            snapshot.connection = ConnectionState::Connected;
            snapshot.hardware_keys = group.keys;
            snapshot
        })
        .collect();

    snapshots.sort_by(|left, right| {
        left.name
            .to_lowercase()
            .cmp(&right.name.to_lowercase())
            .then_with(|| left.key.native_id.cmp(&right.key.native_id))
    });
    snapshots
}

fn push_key(keys: &mut Vec<HardwareKey>, key: HardwareKey) {
    if !keys.contains(&key) {
        keys.push(key);
    }
}

fn category_for_usage(page: u16, usage: u16) -> DeviceCategory {
    match page {
        0x0001 => match usage {
            0x0002 => DeviceCategory::Mouse,
            0x0004 | 0x0005 => DeviceCategory::Gamepad,
            0x0006 => DeviceCategory::Keyboard,
            _ => DeviceCategory::Other,
        },
        0x000C => DeviceCategory::Headset,
        _ => DeviceCategory::Other,
    }
}

const fn category_priority(category: DeviceCategory) -> u8 {
    match category {
        DeviceCategory::Mouse => 5,
        DeviceCategory::Keyboard => 4,
        DeviceCategory::Gamepad => 3,
        DeviceCategory::Headset => 2,
        DeviceCategory::Earbuds => 2,
        DeviceCategory::Speaker => 1,
        DeviceCategory::Receiver | DeviceCategory::Stylus | DeviceCategory::Other => 0,
    }
}

fn name_score(name: &str) -> i32 {
    let name = name.to_lowercase();
    let mut score = i32::try_from(name.len()).unwrap_or(i32::MAX);
    if name.contains("hid-compliant")
        || name.contains("usb input device")
        || name.contains("consumer control")
        || name.contains("system control")
        || name.contains("vendor-defined")
    {
        score -= 40;
    }
    score
}

#[cfg(test)]
mod tests {
    use super::*;

    fn interface(path: &str, container: Option<&str>, page: u16, usage: u16) -> HidInterface {
        HidInterface {
            path: path.into(),
            vendor_id: 0x046D,
            product_id: 0xC548,
            usage_page: page,
            usage,
            serial: Some("ABC123".into()),
            manufacturer: Some("Logitech".into()),
            product: Some("MX Master 3S".into()),
            container_id: container.map(str::to_owned),
        }
    }

    #[test]
    fn groups_collections_by_container_id() {
        let snapshots = group_interfaces(vec![
            interface("path-1", Some("container-1"), 0x0001, 0x0002),
            interface("path-2", Some("container-1"), 0x0001, 0x0006),
        ]);

        assert_eq!(snapshots.len(), 1);
        let snapshot = &snapshots[0];
        assert_eq!(snapshot.name, "MX Master 3S");
        assert_eq!(snapshot.category, DeviceCategory::Mouse);
        assert_eq!(snapshot.connection, ConnectionState::Connected);
        assert_eq!(
            snapshot
                .hardware_keys
                .iter()
                .filter(|key| matches!(key, HardwareKey::InterfacePath(_)))
                .count(),
            2
        );
        assert!(snapshot.hardware_keys.iter().any(
            |key| matches!(key, HardwareKey::WindowsContainerId(value) if value == "container-1")
        ));
    }

    #[test]
    fn falls_back_to_vid_pid_serial_grouping() {
        let snapshots = group_interfaces(vec![
            interface("path-1", None, 0x0001, 0x0002),
            interface("path-2", None, 0x0001, 0x0002),
        ]);

        assert_eq!(snapshots.len(), 1);
        assert!(snapshots[0].hardware_keys.iter().any(|key| matches!(
            key,
            HardwareKey::UsbVidPidSerial {
                vid: 0x046D,
                pid: 0xC548,
                ..
            }
        )));
    }

    #[test]
    fn prefers_specific_collection_categories() {
        let mut generic = interface("path-1", Some("container-1"), 0xFF00, 0x0001);
        generic.product = Some("HID-compliant mouse".into());
        let mouse = interface("path-2", Some("container-1"), 0x0001, 0x0002);

        let snapshots = group_interfaces(vec![generic, mouse]);
        assert_eq!(snapshots[0].category, DeviceCategory::Mouse);
    }

    #[test]
    fn prefers_specific_product_name_over_generic_collection() {
        let mut generic = interface("path-1", Some("container-1"), 0x0001, 0x0002);
        generic.product = Some("USB Input Device".into());
        let mut specific = interface("path-2", Some("container-1"), 0x0001, 0x0006);
        specific.product = Some("Logitech G915".into());

        let snapshots = group_interfaces(vec![generic, specific]);
        assert_eq!(snapshots[0].name, "Logitech G915");
    }

    #[test]
    #[ignore = "requires a HID device"]
    fn enumerates_real_hid_devices() {
        let snapshots = enumerate().expect("HID enumeration");
        for snapshot in snapshots {
            println!(
                "{} {:?} {:?}",
                snapshot.name, snapshot.category, snapshot.transport
            );
        }
    }
}
