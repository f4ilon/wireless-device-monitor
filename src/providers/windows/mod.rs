//! Windows PnP discovery through CfgMgr32.

use std::{
    collections::HashMap,
    sync::mpsc::{Receiver, RecvTimeoutError, Sender},
    time::{Duration, SystemTime},
};

use thiserror::Error;
use tracing::debug;
use windows::Win32::{
    Devices::{
        DeviceAndDriverInstallation::{
            CM_GETIDLIST_FILTER_PRESENT, CM_Get_DevNode_PropertyW, CM_Get_Device_ID_List_SizeW,
            CM_Get_Device_ID_ListW, CM_Get_Device_Interface_PropertyW, CM_LOCATE_DEVNODE_NORMAL,
            CM_Locate_DevNodeW, CR_BUFFER_SMALL, CR_SUCCESS,
        },
        Properties::{
            DEVPKEY_Device_Class, DEVPKEY_Device_ContainerId, DEVPKEY_Device_DeviceDesc,
            DEVPKEY_Device_FriendlyName, DEVPKEY_Device_Manufacturer, DEVPROP_TYPE_GUID,
            DEVPROP_TYPE_STRING, DEVPROPTYPE,
        },
    },
    Foundation::DEVPROPKEY,
};
use windows::core::{GUID, PCWSTR};

use crate::{
    core::{
        battery::{BatteryReading, BatterySlot, Confidence},
        connection::ConnectionState,
        device::{DeviceCategory, ProviderId, Transport},
        identity::{EndpointKey, HardwareKey},
    },
    providers::{
        Capabilities, EndpointSnapshot, ProviderCommand, ProviderError, ProviderEvent,
        ProviderWorker,
    },
};

pub mod battery;

pub const PROVIDER_ID: &str = "windows_pnp";
const RESCAN_INTERVAL: Duration = Duration::from_secs(30);

/// Failure of one CfgMgr32 call.
#[derive(Debug, Error)]
pub enum PnpError {
    #[error("CfgMgr32 call {call} failed with code {code}")]
    ConfigManager { call: &'static str, code: u32 },
}

/// Blocking PnP provider that enumerates present Windows device nodes.
pub struct WindowsPnpProvider;

impl ProviderWorker for WindowsPnpProvider {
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
                    publish_scan(&events, enumerate_present());
                }
                ProviderCommand::SystemResume => {
                    paused = false;
                    publish_scan(&events, enumerate_present());
                }
                ProviderCommand::Suspend => paused = true,
                ProviderCommand::Refresh(endpoint) => {
                    publish_battery(
                        &events,
                        &endpoint,
                        battery::read_level_for_instance(&endpoint.native_id),
                    );
                }
                ProviderCommand::Shutdown => break,
            }
        }
    }
}

fn publish_scan(events: &Sender<ProviderEvent>, scan: Result<PnpScan, PnpError>) {
    match scan {
        Ok(scan) => {
            let _ = events.send(ProviderEvent::EndpointsDiscovered {
                provider: ProviderId::new(PROVIDER_ID),
                snapshots: scan.snapshots,
            });
            for (endpoint, level) in scan.batteries {
                publish_battery(events, &endpoint, Some(level));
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

fn publish_battery(events: &Sender<ProviderEvent>, endpoint: &EndpointKey, level: Option<u8>) {
    let Some(level) = level else {
        debug!(endpoint = %endpoint.native_id, "Bluetooth battery level is unavailable");
        return;
    };
    let Ok(reading) = BatteryReading::new(
        level,
        None,
        SystemTime::now(),
        Confidence::Medium,
        ProviderId::new(PROVIDER_ID),
    ) else {
        return;
    };
    let _ = events.send(ProviderEvent::BatteryUpdated {
        endpoint: endpoint.clone(),
        slot: BatterySlot::Main,
        reading,
    });
}

struct NodeInfo {
    name: String,
    manufacturer: Option<String>,
    class: Option<String>,
    container_id: String,
    mac: Option<String>,
    transport: Transport,
    battery_level: Option<u8>,
}

/// One PnP enumeration result: endpoints plus best-effort battery properties.
pub struct PnpScan {
    pub snapshots: Vec<EndpointSnapshot>,
    pub batteries: Vec<(EndpointKey, u8)>,
}

/// Enumerates present PnP nodes and groups them by physical device.
///
/// # Errors
///
/// Returns an error when the device list cannot be read from CfgMgr32.
pub fn enumerate_present() -> Result<PnpScan, PnpError> {
    let mut selected: HashMap<String, (i32, EndpointSnapshot)> = HashMap::new();
    let mut container_batteries: HashMap<String, u8> = HashMap::new();

    for instance_id in device_instance_ids()? {
        if !is_relevant(&instance_id) {
            continue;
        }
        let Some(node) = read_node(&instance_id) else {
            continue;
        };
        if is_noise(&node.name) {
            continue;
        }
        if let Some(level) = node.battery_level {
            container_batteries
                .entry(node.container_id.clone())
                .or_insert(level);
        }

        let mut snapshot = EndpointSnapshot::new(
            EndpointKey::new(PROVIDER_ID, instance_id.clone()),
            node.name.clone(),
            category_for(&node.name, node.class.as_deref()),
            node.transport,
        );
        snapshot.vendor = node.manufacturer;
        snapshot.connection = ConnectionState::Connected;
        snapshot.add_keys([HardwareKey::WindowsContainerId(node.container_id.clone())]);
        if let Some(mac) = node.mac {
            snapshot.add_keys([HardwareKey::BluetoothMac(mac)]);
        }

        let score = name_score(&node.name);
        match selected.get(&node.container_id) {
            Some((current_score, _)) if *current_score >= score => {}
            _ => {
                selected.insert(node.container_id, (score, snapshot));
            }
        }
    }

    let mut snapshots: Vec<EndpointSnapshot> = Vec::with_capacity(selected.len());
    let mut batteries = Vec::new();
    for (container_id, (_, snapshot)) in selected {
        if let Some(level) = container_batteries.get(&container_id) {
            batteries.push((snapshot.key.clone(), *level));
        }
        snapshots.push(snapshot);
    }
    snapshots.sort_by(|left, right| {
        left.name
            .to_lowercase()
            .cmp(&right.name.to_lowercase())
            .then_with(|| left.key.native_id.cmp(&right.key.native_id))
    });
    debug!(
        count = snapshots.len(),
        batteries = batteries.len(),
        "PnP enumeration finished"
    );
    Ok(PnpScan {
        snapshots,
        batteries,
    })
}

fn device_instance_ids() -> Result<Vec<String>, PnpError> {
    let mut length = 0u32;
    let result = unsafe {
        CM_Get_Device_ID_List_SizeW(&mut length, PCWSTR::null(), CM_GETIDLIST_FILTER_PRESENT)
    };
    if result != CR_SUCCESS {
        return Err(PnpError::ConfigManager {
            call: "CM_Get_Device_ID_List_SizeW",
            code: result.0,
        });
    }

    let mut buffer = vec![0u16; length as usize];
    let result =
        unsafe { CM_Get_Device_ID_ListW(PCWSTR::null(), &mut buffer, CM_GETIDLIST_FILTER_PRESENT) };
    if result != CR_SUCCESS {
        return Err(PnpError::ConfigManager {
            call: "CM_Get_Device_ID_ListW",
            code: result.0,
        });
    }

    let mut ids = Vec::new();
    let mut start = 0;
    for (index, unit) in buffer.iter().enumerate() {
        if *unit != 0 {
            continue;
        }
        if index == start {
            break;
        }
        ids.push(String::from_utf16_lossy(&buffer[start..index]));
        start = index + 1;
    }
    Ok(ids)
}

fn read_node(instance_id: &str) -> Option<NodeInfo> {
    let devinst = locate_devnode(instance_id)?;

    let container_id = read_guid(devinst, &DEVPKEY_Device_ContainerId)
        .map(|guid| format_guid(&guid).to_lowercase())?;
    let friendly = read_string(devinst, &DEVPKEY_Device_FriendlyName);
    let description = read_string(devinst, &DEVPKEY_Device_DeviceDesc);
    let class = read_string(devinst, &DEVPKEY_Device_Class);
    let manufacturer = read_string(devinst, &DEVPKEY_Device_Manufacturer);

    let name = friendly
        .or_else(|| description.clone())
        .or_else(|| class.clone())
        .unwrap_or_else(|| instance_id.to_owned());

    Some(NodeInfo {
        name,
        manufacturer,
        class,
        container_id,
        mac: mac_from_instance(instance_id),
        transport: transport_from_instance(instance_id),
        battery_level: battery::read_level(devinst),
    })
}

fn locate_devnode(instance_id: &str) -> Option<u32> {
    let wide: Vec<u16> = instance_id
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let mut devinst = 0u32;
    let result = unsafe {
        CM_Locate_DevNodeW(
            &mut devinst,
            PCWSTR::from_raw(wide.as_ptr()),
            CM_LOCATE_DEVNODE_NORMAL,
        )
    };
    if result != CR_SUCCESS {
        debug!(instance_id, code = result.0, "CM_Locate_DevNodeW failed");
        return None;
    }
    Some(devinst)
}

/// Reads `DEVPKEY_Device_ContainerId` for a HID interface path.
///
/// # Errors
///
/// CfgMgr32 failures are returned as `None`; the caller falls back to a
/// synthetic key.
#[must_use]
pub fn interface_container_id(interface_path: &str) -> Option<String> {
    let wide: Vec<u16> = interface_path
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let mut property_type = DEVPROPTYPE::default();
    let mut size = 0u32;

    let result = unsafe {
        CM_Get_Device_Interface_PropertyW(
            PCWSTR::from_raw(wide.as_ptr()),
            &DEVPKEY_Device_ContainerId,
            &mut property_type,
            None,
            &mut size,
            0,
        )
    };
    if (result != CR_SUCCESS && result != CR_BUFFER_SMALL)
        || property_type != DEVPROP_TYPE_GUID
        || size < 16
    {
        return None;
    }

    let mut buffer = vec![0u8; size as usize];
    let mut written = size;
    let result = unsafe {
        CM_Get_Device_Interface_PropertyW(
            PCWSTR::from_raw(wide.as_ptr()),
            &DEVPKEY_Device_ContainerId,
            &mut property_type,
            Some(buffer.as_mut_ptr()),
            &mut written,
            0,
        )
    };
    if result != CR_SUCCESS {
        return None;
    }

    buffer.truncate(written as usize);
    unsafe { read_guid_bytes(&buffer) }.map(|guid| format_guid(&guid).to_lowercase())
}

fn read_string(devinst: u32, key: &DEVPROPKEY) -> Option<String> {
    let (property_type, bytes) = read_property(devinst, key)?;
    if property_type != DEVPROP_TYPE_STRING || bytes.len() < 2 {
        return None;
    }

    let units: Vec<u16> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|chunk| u16::from_le_bytes(*chunk))
        .collect();
    let value = String::from_utf16_lossy(&units);
    let value = value.trim_end_matches('\0').trim();
    (!value.is_empty()).then(|| value.to_owned())
}

fn read_guid(devinst: u32, key: &DEVPROPKEY) -> Option<GUID> {
    let (property_type, bytes) = read_property(devinst, key)?;
    if property_type != DEVPROP_TYPE_GUID || bytes.len() < 16 {
        return None;
    }
    unsafe { read_guid_bytes(&bytes) }
}

fn read_property(devinst: u32, key: &DEVPROPKEY) -> Option<(DEVPROPTYPE, Vec<u8>)> {
    let mut property_type = DEVPROPTYPE::default();
    let mut size = 0u32;
    let result =
        unsafe { CM_Get_DevNode_PropertyW(devinst, key, &mut property_type, None, &mut size, 0) };
    if (result != CR_SUCCESS && result != CR_BUFFER_SMALL) || size == 0 {
        return None;
    }

    let mut buffer = vec![0u8; size as usize];
    let mut written = size;
    let result = unsafe {
        CM_Get_DevNode_PropertyW(
            devinst,
            key,
            &mut property_type,
            Some(buffer.as_mut_ptr()),
            &mut written,
            0,
        )
    };
    if result != CR_SUCCESS {
        return None;
    }
    buffer.truncate(written as usize);
    Some((property_type, buffer))
}

unsafe fn read_guid_bytes(bytes: &[u8]) -> Option<GUID> {
    if bytes.len() < 16 {
        return None;
    }
    // SAFETY: the caller guarantees at least 16 bytes, and DEVPROP_TYPE_GUID
    // stores a GUID in its native memory layout.
    Some(unsafe { std::ptr::read_unaligned(bytes.as_ptr().cast::<GUID>()) })
}

fn format_guid(guid: &GUID) -> String {
    format!(
        "{:08x}-{:04x}-{:04x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        guid.data1,
        guid.data2,
        guid.data3,
        guid.data4[0],
        guid.data4[1],
        guid.data4[2],
        guid.data4[3],
        guid.data4[4],
        guid.data4[5],
        guid.data4[6],
        guid.data4[7],
    )
}

fn is_relevant(instance_id: &str) -> bool {
    const PREFIXES: &[&str] = &["BTHENUM\\", "BTHLE\\", "BTHLEDEVICE\\", "BTHHFENUM\\"];
    PREFIXES
        .iter()
        .any(|prefix| instance_id.starts_with(prefix))
}

fn is_noise(name: &str) -> bool {
    let name = name.to_lowercase();
    const NOISE: &[&str] = &[
        "protocol tdi",
        "enumerator",
        "root hub",
        "usb hub",
        "host controller",
        "generic bluetooth adapter",
        "microsoft bluetooth",
        "bluetooth radio",
        "wireless bluetooth",
        "концентратор",
        "хост-контроллер",
        "радио bluetooth",
        "bluetooth-адаптер",
    ];
    NOISE.iter().any(|pattern| name.contains(pattern))
}

fn name_score(name: &str) -> i32 {
    let name = name.to_lowercase();
    let mut score = i32::try_from(name.len()).unwrap_or(i32::MAX);
    if name.contains("generic") || name.contains("input device") {
        score -= 40;
    }
    if name.contains("logitech")
        || name.contains("razer")
        || name.contains("steelseries")
        || name.contains("hyperx")
        || name.contains("corsair")
        || name.contains("huawei")
        || name.contains("xiaomi")
        || name.contains("sony")
    {
        score += 20;
    }
    score
}

pub(crate) fn transport_from_instance(instance_id: &str) -> Transport {
    if instance_id.starts_with("BTHLE\\") {
        Transport::Ble
    } else if instance_id.starts_with("BTHENUM\\")
        || instance_id.starts_with("BTHLEDEVICE\\")
        || instance_id.starts_with("BTHHFENUM\\")
    {
        Transport::BluetoothClassic
    } else if instance_id.starts_with("USB\\") || instance_id.starts_with("HID\\") {
        Transport::UsbHid
    } else {
        Transport::Unknown
    }
}

pub(crate) fn mac_from_instance(instance_id: &str) -> Option<String> {
    if !instance_id.starts_with("BTH") {
        return None;
    }
    for segment in instance_id.split('\\') {
        let candidate = segment.strip_prefix("Dev_").unwrap_or(segment);
        let candidate = candidate.split('&').next().unwrap_or(candidate);
        if candidate.len() == 12 && candidate.chars().all(|unit| unit.is_ascii_hexdigit()) {
            return Some(candidate.to_lowercase());
        }
    }
    None
}

pub(crate) fn category_for(name: &str, class: Option<&str>) -> DeviceCategory {
    let text = format!("{} {}", name, class.unwrap_or_default()).to_lowercase();

    if text.contains("mouse") || text.contains("мышь") {
        DeviceCategory::Mouse
    } else if text.contains("keyboard") || text.contains("клавиатур") {
        DeviceCategory::Keyboard
    } else if text.contains("earbud") || text.contains("buds") || text.contains("наушник") {
        DeviceCategory::Earbuds
    } else if text.contains("headset")
        || text.contains("headphone")
        || text.contains("гарнитур")
        || text.contains("audio")
        || text.contains("media")
    {
        DeviceCategory::Headset
    } else if text.contains("gamepad") || text.contains("controller") || text.contains("joystick") {
        DeviceCategory::Gamepad
    } else if text.contains("receiver") || text.contains("dongle") || text.contains("приёмник")
    {
        DeviceCategory::Receiver
    } else if text.contains("speaker") || text.contains("динамик") {
        DeviceCategory::Speaker
    } else if text.contains("stylus") || text.contains("pen") {
        DeviceCategory::Stylus
    } else {
        DeviceCategory::Other
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_bluetooth_transports() {
        assert_eq!(
            transport_from_instance("BTHLE\\Dev_001122AABBCC\\7"),
            Transport::Ble
        );
        assert_eq!(
            transport_from_instance("BTHENUM\\{00001124-0000-1000-8000-00805f9b34fb}_VID&0002046d"),
            Transport::BluetoothClassic
        );
        assert_eq!(
            transport_from_instance("USB\\VID_046D&PID_C548\\1234"),
            Transport::UsbHid
        );
    }

    #[test]
    fn extracts_bluetooth_mac() {
        assert_eq!(
            mac_from_instance("BTHENUM\\Dev_001122AABBCC\\7&2F1A2B3C&0&00000000"),
            Some("001122aabbcc".into())
        );
        assert_eq!(mac_from_instance("USB\\VID_046D&PID_C548\\1234"), None);
    }

    #[test]
    fn categorizes_devices_by_name_and_class() {
        assert_eq!(
            category_for("MX Master 3S", Some("Mouse")),
            DeviceCategory::Mouse
        );
        assert_eq!(
            category_for("Logitech G915", Some("Keyboard")),
            DeviceCategory::Keyboard
        );
        assert_eq!(
            category_for("Arctis Nova Pro", Some("MEDIA")),
            DeviceCategory::Headset
        );
        assert!(category_for("Unknown thing", None) == DeviceCategory::Other);
    }

    #[test]
    fn filters_service_noise() {
        assert!(is_noise("Bluetooth Device (RFCOMM Protocol TDI)"));
        assert!(is_noise("Microsoft Bluetooth Enumerator"));
        assert!(!is_noise("MX Master 3S"));
    }

    #[test]
    fn prefers_specific_names() {
        assert!(name_score("Logitech MX Master 3S") > name_score("USB Input Device"));
    }

    #[test]
    #[ignore = "requires Bluetooth hardware"]
    fn enumerates_real_pnp_devices() {
        let scan = enumerate_present().expect("PnP enumeration");
        for snapshot in scan.snapshots {
            println!(
                "{} {:?} {:?}",
                snapshot.name, snapshot.category, snapshot.transport
            );
        }
        for (endpoint, level) in scan.batteries {
            println!("{} battery {}%", endpoint.native_id, level);
        }
    }
}
