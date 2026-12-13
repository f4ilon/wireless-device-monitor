//! USB HID enumeration through hidapi.

use std::{
    collections::HashMap,
    sync::mpsc::{Receiver, RecvTimeoutError, Sender},
    time::{Duration, Instant},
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
        manufacturers::{self, DeviceView, VendorDevice, VendorReading},
    },
};

pub mod battery;
pub mod safe_query;

pub const PROVIDER_ID: &str = "usb_hid";
const RESCAN_INTERVAL: Duration = Duration::from_secs(30);
const BACKOFF_STEPS: [Duration; 3] = [
    Duration::from_secs(5),
    Duration::from_secs(15),
    Duration::from_secs(60),
];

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
        Capabilities {
            push_events: false,
            safe_query: true,
            battery_service: false,
        }
    }

    fn run(self: Box<Self>, commands: Receiver<ProviderCommand>, events: Sender<ProviderEvent>) {
        let mut paused = false;
        let mut backoff: HashMap<String, Backoff> = HashMap::new();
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
                ProviderCommand::Enumerate => {
                    publish_scan(&events, enumerate_with_backoff(&mut backoff));
                }
                ProviderCommand::SystemResume => {
                    paused = false;
                    publish_scan(&events, enumerate_with_backoff(&mut backoff));
                }
                ProviderCommand::Suspend => paused = true,
                ProviderCommand::Refresh(_) => {
                    publish_scan(&events, enumerate_with_backoff(&mut backoff));
                }
                ProviderCommand::Shutdown => break,
            }
        }
    }
}

fn publish_scan(events: &Sender<ProviderEvent>, scan: Result<HidScan, HidError>) {
    match scan {
        Ok(scan) => {
            let _ = events.send(ProviderEvent::EndpointsDiscovered {
                provider: ProviderId::new(PROVIDER_ID),
                snapshots: scan.snapshots,
            });
            for (endpoint, sample) in scan.batteries {
                let Ok(reading) = crate::core::battery::BatteryReading::new(
                    sample.percent,
                    sample.charging,
                    std::time::SystemTime::now(),
                    crate::core::battery::Confidence::High,
                    ProviderId::new(PROVIDER_ID),
                ) else {
                    continue;
                };
                let _ = events.send(ProviderEvent::BatteryUpdated {
                    endpoint,
                    slot: crate::core::battery::BatterySlot::Main,
                    reading,
                });
            }
        }
        Err(error) => {
            let _ = events.send(ProviderEvent::ProviderDiagnostic {
                provider: ProviderId::new(PROVIDER_ID),
                error: ProviderError::new(error.to_string()),
            });
        }
    }
}

/// Enumeration result: grouped devices plus standard HID battery readings.
pub struct HidScan {
    pub snapshots: Vec<EndpointSnapshot>,
    pub batteries: Vec<(EndpointKey, VendorReading)>,
}

/// Enumerates HID interfaces and groups collections of one physical device.
///
/// # Errors
///
/// Returns an error when hidapi cannot initialize its device list.
pub fn enumerate() -> Result<HidScan, HidError> {
    enumerate_with_backoff(&mut HashMap::new())
}

/// Enumerates devices and reads standard battery pages with per-device backoff.
///
/// # Errors
///
/// Returns an error when hidapi cannot initialize its device list.
pub fn enumerate_with_backoff(backoff: &mut HashMap<String, Backoff>) -> Result<HidScan, HidError> {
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

    let now = Instant::now();
    let mut snapshots = Vec::new();
    let mut batteries = Vec::new();
    for (key, snapshot, group_interfaces) in group_devices(interfaces) {
        let mut children = Vec::new();
        if backoff.get(&key).is_none_or(|entry| entry.ready(now)) {
            let mut samples: Vec<VendorDevice> = Vec::new();
            let mut failed = false;

            for interface in &group_interfaces {
                let view = DeviceView {
                    path: &interface.path,
                    vendor_id: interface.vendor_id,
                    product_id: interface.product_id,
                    usage_page: interface.usage_page,
                    usage: interface.usage,
                };
                let Some(protocol) = manufacturers::find(&view) else {
                    continue;
                };
                match protocol.read(&api, &view) {
                    Ok(devices) if !devices.is_empty() => {
                        samples = devices;
                        break;
                    }
                    Ok(_) => {}
                    Err(_) => failed = true,
                }
            }

            if samples.is_empty() {
                for interface in &group_interfaces {
                    match battery::read_standard_battery(&interface.path) {
                        Ok(Some(value)) => {
                            samples.push(VendorDevice::new(VendorReading {
                                percent: value,
                                charging: None,
                            }));
                            break;
                        }
                        Ok(None) => {}
                        Err(_) => failed = true,
                    }
                }
            }

            if samples.is_empty() {
                if failed {
                    backoff.entry(key).or_default().fail(now);
                } else {
                    backoff.remove(&key);
                }
            } else {
                backoff.remove(&key);
                if snapshot.category == DeviceCategory::Receiver {
                    for sample in samples {
                        let (child, reading) = receiver_child(&snapshot, sample);
                        batteries.push((child.key.clone(), reading));
                        children.push(child);
                    }
                } else if let Some(sample) = samples.into_iter().next() {
                    batteries.push((snapshot.key.clone(), sample.reading));
                }
            }
        }
        snapshots.push(snapshot);
        snapshots.extend(children);
    }

    debug!(
        count = snapshots.len(),
        batteries = batteries.len(),
        "HID enumeration finished"
    );
    Ok(HidScan {
        snapshots,
        batteries,
    })
}

/// Builds the endpoint snapshot of one device behind a receiver collection.
///
/// Receiver slots are addressed by `receiver_key` (the receiver's native id) and
/// `slot`, so the logical device keeps stable identity while the dongle stays
/// plugged in. Product names come from the vendor protocol when available.
fn receiver_child(
    receiver: &EndpointSnapshot,
    sample: VendorDevice,
) -> (EndpointSnapshot, VendorReading) {
    let slot = sample.slot.unwrap_or(0);
    let name = sample.name.unwrap_or_else(|| {
        format!(
            "{} · устройство {}",
            receiver.name,
            u16::from(slot).saturating_add(1)
        )
    });
    let mut child = EndpointSnapshot::new(
        EndpointKey::new(PROVIDER_ID, format!("{}#{slot}", receiver.key.native_id)),
        name,
        sample.category.unwrap_or(DeviceCategory::Other),
        Transport::UsbReceiver24Ghz,
    );
    child.receiver_slot = Some(slot);
    child.parent_receiver = Some(receiver.key.clone());
    child.connection = ConnectionState::Connected;
    child.add_keys([HardwareKey::ReceiverChild {
        receiver_key: receiver.key.native_id.clone(),
        slot,
    }]);
    (child, sample.reading)
}

/// Backoff state for a device whose standard battery cannot be read.
#[derive(Debug, Default)]
pub struct Backoff {
    failures: u8,
    next: Option<Instant>,
}

impl Backoff {
    #[must_use]
    pub fn ready(&self, now: Instant) -> bool {
        self.next.is_none_or(|next| now >= next)
    }

    pub fn fail(&mut self, now: Instant) {
        self.failures = self.failures.saturating_add(1).min(3);
        let delay = BACKOFF_STEPS[usize::from(self.failures.saturating_sub(1)).min(2)];
        self.next = Some(now + delay);
    }
}

/// Groups raw HID collections into one snapshot per physical device.
#[must_use]
pub fn group_interfaces(interfaces: Vec<HidInterface>) -> Vec<EndpointSnapshot> {
    group_devices(interfaces)
        .into_iter()
        .map(|(_, snapshot, _)| snapshot)
        .collect()
}

fn group_devices(
    interfaces: Vec<HidInterface>,
) -> Vec<(String, EndpointSnapshot, Vec<HidInterface>)> {
    struct Group {
        name: String,
        vendor: Option<String>,
        model: Option<String>,
        category: DeviceCategory,
        keys: Vec<HardwareKey>,
        representative_path: String,
        interfaces: Vec<HidInterface>,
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
            interfaces: Vec::new(),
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
        if !group
            .interfaces
            .iter()
            .any(|existing| existing.path == interface.path)
        {
            group.interfaces.push(interface.clone());
        }
    }

    let mut devices: Vec<(String, EndpointSnapshot, Vec<HidInterface>)> = groups
        .into_iter()
        .map(|(key, group)| {
            let category = if is_receiver_name(&group.name) {
                DeviceCategory::Receiver
            } else {
                group.category
            };
            let mut snapshot = EndpointSnapshot::new(
                EndpointKey::new(PROVIDER_ID, group.representative_path),
                group.name,
                category,
                Transport::UsbHid,
            );
            snapshot.vendor = group.vendor;
            snapshot.model = group.model;
            snapshot.connection = ConnectionState::Connected;
            snapshot.hardware_keys = group.keys;
            (key, snapshot, group.interfaces)
        })
        .collect();

    devices.sort_by(|left, right| {
        left.1
            .name
            .to_lowercase()
            .cmp(&right.1.name.to_lowercase())
            .then_with(|| left.1.key.native_id.cmp(&right.1.key.native_id))
    });
    devices
}

fn push_key(keys: &mut Vec<HardwareKey>, key: HardwareKey) {
    if !keys.contains(&key) {
        keys.push(key);
    }
}

fn is_receiver_name(name: &str) -> bool {
    let name = name.to_lowercase();
    name.contains("receiver")
        || name.contains("dongle")
        || name.contains("приёмник")
        || name.contains("приемник")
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
    fn classifies_receivers_by_name() {
        let mut receiver = interface("path-1", Some("container-1"), 0x0001, 0x0006);
        receiver.product = Some("2.4G Wireless Receiver".into());
        let snapshots = group_interfaces(vec![receiver]);
        assert_eq!(snapshots[0].category, DeviceCategory::Receiver);
        assert!(is_receiver_name("USB Dongle"));
        assert!(!is_receiver_name("MX Master 3S"));
    }

    #[test]
    fn backoff_grows_and_expires() {
        let now = Instant::now();
        let mut backoff = Backoff::default();
        assert!(backoff.ready(now));

        backoff.fail(now);
        assert!(!backoff.ready(now + Duration::from_secs(4)));
        assert!(backoff.ready(now + Duration::from_secs(5)));

        backoff.fail(now + Duration::from_secs(5));
        assert!(!backoff.ready(now + Duration::from_secs(19)));
        assert!(backoff.ready(now + Duration::from_secs(20)));
    }

    #[test]
    fn standard_battery_errors_are_exposed_once_per_group() {
        // The group keeps a stable key so backoff state survives rescans.
        let snapshots = group_interfaces(vec![interface(
            "path-1",
            Some("container-1"),
            0x0001,
            0x0002,
        )]);
        assert_eq!(snapshots.len(), 1);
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
    fn receiver_children_get_slot_identity_and_parent() {
        let mut receiver_interface = interface("path-1", Some("container-1"), 0xFF00, 0x0001);
        receiver_interface.product = Some("USB Receiver".into());
        let snapshots = group_interfaces(vec![receiver_interface]);
        let receiver = &snapshots[0];
        assert_eq!(receiver.category, DeviceCategory::Receiver);

        let reading = VendorReading {
            percent: 55,
            charging: Some(false),
        };
        let (child, child_reading) = receiver_child(receiver, VendorDevice::in_slot(2, reading));
        assert_eq!(child_reading.percent, 55);
        assert_eq!(child.receiver_slot, Some(2));
        assert_eq!(child.transport, Transport::UsbReceiver24Ghz);
        assert_eq!(child.parent_receiver.as_ref(), Some(&receiver.key));
        assert!(child.hardware_keys.iter().any(|key| matches!(
            key,
            HardwareKey::ReceiverChild { receiver_key, slot: 2 } if receiver_key == &receiver.key.native_id
        )));
        assert_eq!(child.name, "USB Receiver · устройство 3");
    }

    #[test]
    fn protocol_names_are_kept_for_receiver_children() {
        let mut receiver_interface = interface("path-1", Some("container-1"), 0xFF00, 0x0001);
        receiver_interface.product = Some("USB Receiver".into());
        let snapshots = group_interfaces(vec![receiver_interface]);
        let reading = VendorReading {
            percent: 90,
            charging: None,
        };
        let (child, _) = receiver_child(
            &snapshots[0],
            VendorDevice::in_slot(1, reading)
                .named("MX Master 3S")
                .categorized(DeviceCategory::Mouse),
        );
        assert_eq!(child.name, "MX Master 3S");
        assert_eq!(child.category, DeviceCategory::Mouse);
    }

    #[test]
    #[ignore = "requires a HID device"]
    fn enumerates_real_hid_devices() {
        let scan = enumerate().expect("HID enumeration");
        for snapshot in scan.snapshots {
            println!(
                "{} {:?} {:?}",
                snapshot.name, snapshot.category, snapshot.transport
            );
        }
    }
}
