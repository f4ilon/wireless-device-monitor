//! Best-effort `DEVPKEY_Bluetooth_BatteryLevel` reader.
//!
//! The property is undocumented and is populated from the HFP battery
//! indicator, so it is treated as `Confidence::Medium` metadata. Failures are
//! normal and never turn a known device into an error.

use windows::{
    Win32::{
        Devices::Properties::{DEVPKEY_Device_ContainerId, DEVPROP_TYPE_BYTE, DEVPROPTYPE},
        Foundation::DEVPROPKEY,
    },
    core::GUID,
};

/// `{104EA319-6EE2-4701-BD47-8DDBF425BBE5}`, PID 2, `DEVPROP_TYPE_BYTE`.
pub const DEVPKEY_BLUETOOTH_BATTERY_LEVEL: DEVPROPKEY = DEVPROPKEY {
    fmtid: GUID {
        data1: 0x104e_a319,
        data2: 0x6ee2,
        data3: 0x4701,
        data4: [0xbd, 0x47, 0x8d, 0xdb, 0xf4, 0x25, 0xbb, 0xe5],
    },
    pid: 2,
};

/// Reads the battery property from one device node.
#[must_use]
pub fn read_level(devinst: u32) -> Option<u8> {
    let (property_type, bytes) = super::read_property(devinst, &DEVPKEY_BLUETOOTH_BATTERY_LEVEL)?;
    parse_battery_property(property_type, &bytes)
}

/// Reads the battery property for an instance ID, falling back to sibling
/// nodes of the same container (the value may live on a service child node).
#[must_use]
pub fn read_level_for_instance(instance_id: &str) -> Option<u8> {
    let devinst = super::locate_devnode(instance_id)?;
    if let Some(level) = read_level(devinst) {
        return Some(level);
    }

    let container = super::read_guid(devinst, &DEVPKEY_Device_ContainerId)?;
    for candidate in super::device_instance_ids().ok()? {
        if !super::is_relevant(&candidate) {
            continue;
        }
        let Some(candidate_devinst) = super::locate_devnode(&candidate) else {
            continue;
        };
        if super::read_guid(candidate_devinst, &DEVPKEY_Device_ContainerId) != Some(container) {
            continue;
        }
        if let Some(level) = read_level(candidate_devinst) {
            return Some(level);
        }
    }
    None
}

/// Validates a raw `DEVPKEY_Bluetooth_BatteryLevel` value.
#[must_use]
pub fn parse_battery_property(property_type: DEVPROPTYPE, value: &[u8]) -> Option<u8> {
    if property_type != DEVPROP_TYPE_BYTE {
        return None;
    }
    value.first().copied().filter(|level| *level <= 100)
}

#[cfg(test)]
mod tests {
    use windows::Win32::Devices::Properties::{DEVPROP_TYPE_GUID, DEVPROP_TYPE_STRING};

    use super::*;

    #[test]
    fn accepts_valid_byte_values() {
        assert_eq!(parse_battery_property(DEVPROP_TYPE_BYTE, &[0]), Some(0));
        assert_eq!(parse_battery_property(DEVPROP_TYPE_BYTE, &[57]), Some(57));
        assert_eq!(parse_battery_property(DEVPROP_TYPE_BYTE, &[100]), Some(100));
    }

    #[test]
    fn rejects_out_of_range_and_short_values() {
        assert_eq!(parse_battery_property(DEVPROP_TYPE_BYTE, &[101]), None);
        assert_eq!(parse_battery_property(DEVPROP_TYPE_BYTE, &[]), None);
    }

    #[test]
    fn rejects_unexpected_property_types() {
        assert_eq!(parse_battery_property(DEVPROP_TYPE_STRING, &[50, 0]), None);
        assert_eq!(parse_battery_property(DEVPROP_TYPE_GUID, &[50]), None);
    }

    #[test]
    fn property_key_matches_the_documented_guid() {
        assert_eq!(DEVPKEY_BLUETOOTH_BATTERY_LEVEL.pid, 2);
        assert_eq!(DEVPKEY_BLUETOOTH_BATTERY_LEVEL.fmtid.data1, 0x104e_a319);
    }
}
