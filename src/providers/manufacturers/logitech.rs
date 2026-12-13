//! Logitech HID++ 2.0 battery reader.

use hidapi::HidDevice;

use crate::core::device::DeviceCategory;

use super::{
    DeviceView, VendorDevice, VendorProtocol, VendorReading, VendorResult as Result, open,
};

const TIMEOUT_MS: i32 = 250;
const ROOT: u8 = 0x00;
const UNIFIED_BATTERY: u16 = 0x1004;
const BATTERY_STATUS: u16 = 0x1000;
const BATTERY_VOLTAGE: u16 = 0x1001;
const DEVICE_NAME: u16 = 0x0005;
const MAX_NAME_LENGTH: usize = 64;

/// Result of a `getFeature` request on a receiver slot.
enum FeatureLookup {
    Found(u8),
    Missing,
    /// HID++ error `0x08`: the receiver has no device paired in this slot.
    EmptySlot,
}

pub struct Logitech;

impl VendorProtocol for Logitech {
    fn name(&self) -> &'static str {
        "logitech"
    }

    fn matches(&self, device: &DeviceView<'_>) -> bool {
        device.is_vendor(0x046D)
            && device.usage_page == 0xFF00
            && matches!(device.usage, 0x0001 | 0x0002)
    }

    fn read(&self, api: &hidapi::HidApi, device: &DeviceView<'_>) -> Result<Vec<VendorDevice>> {
        let mut handle = open(api, device.path)?;
        let report_id = if device.usage == 0x0001 { 0x10 } else { 0x11 };
        let mut devices = Vec::new();

        // Direct devices answer at 0xFF; receivers expose paired devices in 1..6.
        for index in [0xFF, 1, 2, 3, 4, 5, 6] {
            let Some(reading) = read_index(&mut handle, report_id, index)? else {
                continue;
            };
            if index == 0xFF {
                devices.push(VendorDevice::new(reading));
                continue;
            }
            let mut child = VendorDevice::in_slot(index, reading);
            if let Some(name) = read_slot_name(&mut handle, report_id, index)? {
                child = child.named(&name);
            }
            if let Some(category) = read_slot_kind(&mut handle, report_id, index)? {
                child = child.categorized(category);
            }
            devices.push(child);
        }
        Ok(devices)
    }
}

fn read_index(handle: &mut HidDevice, report_id: u8, index: u8) -> Result<Option<VendorReading>> {
    let SlotProbe::Feature(unified) = feature_or_skip(handle, report_id, index, UNIFIED_BATTERY)?
    else {
        return Ok(None);
    };
    if let Some(feature) = unified
        && let Some(reading) = query_level(handle, report_id, index, feature, 1)?
    {
        return Ok(Some(reading));
    }
    let SlotProbe::Feature(status) = feature_or_skip(handle, report_id, index, BATTERY_STATUS)?
    else {
        return Ok(None);
    };
    if let Some(feature) = status
        && let Some(reading) = query_level(handle, report_id, index, feature, 0)?
    {
        return Ok(Some(reading));
    }
    let SlotProbe::Feature(voltage) = feature_or_skip(handle, report_id, index, BATTERY_VOLTAGE)?
    else {
        return Ok(None);
    };
    if let Some(feature) = voltage {
        return query_voltage(handle, report_id, index, feature);
    }
    Ok(None)
}

/// Result of probing one feature with an early exit for empty receiver slots.
enum SlotProbe {
    Feature(Option<u8>),
    Empty,
}

/// Returns `Empty` for a slot without a paired device so the caller does not
/// query the remaining features (each is a separate round trip).
fn feature_or_skip(
    handle: &mut HidDevice,
    report_id: u8,
    index: u8,
    feature: u16,
) -> Result<SlotProbe> {
    Ok(match find_feature(handle, report_id, index, feature)? {
        FeatureLookup::Found(found) => SlotProbe::Feature(Some(found)),
        FeatureLookup::Missing => SlotProbe::Feature(None),
        FeatureLookup::EmptySlot => SlotProbe::Empty,
    })
}

fn read_slot_name(handle: &mut HidDevice, report_id: u8, index: u8) -> Result<Option<String>> {
    let SlotProbe::Feature(feature) = feature_or_skip(handle, report_id, index, DEVICE_NAME)?
    else {
        return Ok(None);
    };
    let Some(feature) = feature else {
        return Ok(None);
    };
    let request = build(report_id, index, feature, 0x00, &[]);
    let Some(reply) = exchange(handle, &request)? else {
        return Ok(None);
    };
    let Some(&length) = reply.get(4) else {
        return Ok(None);
    };
    let length = usize::from(length);
    if length == 0 || length > MAX_NAME_LENGTH {
        return Ok(None);
    }

    let mut bytes = Vec::with_capacity(length);
    while bytes.len() < length {
        let offset = u8::try_from(bytes.len()).unwrap_or(u8::MAX);
        let request = build(report_id, index, feature, 0x01, &[offset]);
        let Some(reply) = exchange(handle, &request)? else {
            return Ok(None);
        };
        if reply.len() <= 4 || reply[2] != feature {
            return Ok(None);
        }
        let take = (length - bytes.len()).min(reply.len() - 4);
        bytes.extend_from_slice(&reply[4..4 + take]);
    }
    Ok(String::from_utf8(bytes).ok())
}

fn read_slot_kind(
    handle: &mut HidDevice,
    report_id: u8,
    index: u8,
) -> Result<Option<DeviceCategory>> {
    let SlotProbe::Feature(feature) = feature_or_skip(handle, report_id, index, DEVICE_NAME)?
    else {
        return Ok(None);
    };
    let Some(feature) = feature else {
        return Ok(None);
    };
    let request = build(report_id, index, feature, 0x02, &[]);
    let Some(reply) = exchange(handle, &request)? else {
        return Ok(None);
    };
    if reply.len() < 5 || reply[2] != feature {
        return Ok(None);
    }
    Ok(category_from_kind(reply[4]))
}

/// Maps the HID++ `DEVICE_NAME` device kind to a category (Solaar constants).
fn category_from_kind(kind: u8) -> Option<DeviceCategory> {
    match kind {
        0x00 | 0x02 => Some(DeviceCategory::Keyboard),
        0x03 | 0x05 => Some(DeviceCategory::Mouse),
        0x07 => Some(DeviceCategory::Receiver),
        _ => None,
    }
}

fn find_feature(
    handle: &mut HidDevice,
    report_id: u8,
    index: u8,
    feature: u16,
) -> Result<FeatureLookup> {
    let request = build(
        report_id,
        index,
        ROOT,
        0x00,
        &[(feature >> 8) as u8, feature as u8],
    );
    let Some(reply) = exchange(handle, &request)? else {
        return Ok(FeatureLookup::Missing);
    };
    if reply.len() < 5 {
        return Ok(FeatureLookup::Missing);
    }
    if reply[2] == 0xFF || reply[2] == 0x8F {
        return Ok(if reply.get(5) == Some(&0x08) {
            FeatureLookup::EmptySlot
        } else {
            FeatureLookup::Missing
        });
    }
    Ok(match reply[4] {
        0 => FeatureLookup::Missing,
        found => FeatureLookup::Found(found),
    })
}

fn query_level(
    handle: &mut HidDevice,
    report_id: u8,
    index: u8,
    feature: u8,
    function: u8,
) -> Result<Option<VendorReading>> {
    let request = build(report_id, index, feature, function, &[]);
    let Some(reply) = exchange(handle, &request)? else {
        return Ok(None);
    };
    if reply.len() < 7 || reply[2] == 0xFF || reply[2] != feature {
        return Ok(None);
    }
    let percent = reply[4];
    if percent > 100 {
        return Ok(None);
    }
    let charging = match reply.get(6) {
        Some(0) => Some(false),
        Some(_) => Some(true),
        None => None,
    };
    Ok(VendorReading::new(percent, charging))
}

fn query_voltage(
    handle: &mut HidDevice,
    report_id: u8,
    index: u8,
    feature: u8,
) -> Result<Option<VendorReading>> {
    let request = build(report_id, index, feature, 0x00, &[]);
    let Some(reply) = exchange(handle, &request)? else {
        return Ok(None);
    };
    if reply.len() < 7 || reply[2] != feature {
        return Ok(None);
    }
    let voltage = u16::from_be_bytes([reply[4], reply[5]]);
    let charging = reply.get(6).map(|flags| flags & 0x80 != 0);
    let percent = voltage_to_percent(voltage);
    Ok(VendorReading::new(percent, charging))
}

fn build(report_id: u8, index: u8, feature: u8, function: u8, params: &[u8]) -> Vec<u8> {
    let length = if report_id == 0x10 { 7 } else { 20 };
    let mut request = vec![0u8; length];
    request[0] = report_id;
    request[1] = index;
    request[2] = feature;
    request[3] = (function << 4) | 0x01;
    let end = (4 + params.len()).min(length);
    request[4..end].copy_from_slice(&params[..end - 4]);
    request
}

fn exchange(handle: &mut HidDevice, request: &[u8]) -> Result<Option<Vec<u8>>> {
    handle.write(request)?;
    let mut reply = [0u8; 32];
    let read = handle.read_timeout(&mut reply, TIMEOUT_MS)?;
    if read == 0 {
        return Ok(None);
    }
    Ok(Some(reply[..read].to_vec()))
}

fn voltage_to_percent(voltage_mv: u16) -> u8 {
    const MIN: u16 = 3000;
    const MAX: u16 = 4200;
    if voltage_mv <= MIN {
        0
    } else if voltage_mv >= MAX {
        100
    } else {
        u8::try_from(u32::from(voltage_mv - MIN) * 100 / u32::from(MAX - MIN)).unwrap_or(100)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_long_report_for_receiver() {
        let request = build(0x11, 1, 0, 0, &[0x10, 0x04]);
        assert_eq!(request.len(), 20);
        assert_eq!(request[..6], [0x11, 1, 0, 0x01, 0x10, 0x04]);
    }

    #[test]
    fn parses_unified_battery_reply() {
        let reply = [0x11, 0xFF, 0x04, 0x11, 0x5A, 0x00, 0x01];
        let request = build(0x11, 0xFF, 0x04, 0x01, &[]);
        assert_eq!(request[3], 0x11);
        // 0x5A = 90, status byte 1 = charging.
        let reading = VendorReading::new(reply[4], Some(true)).expect("valid");
        assert_eq!(reading.percent, 90);
    }

    #[test]
    fn voltage_is_scaled() {
        assert_eq!(voltage_to_percent(3000), 0);
        assert_eq!(voltage_to_percent(4200), 100);
        assert_eq!(voltage_to_percent(3600), 50);
    }

    #[test]
    fn only_logitech_vendor_collections_match() {
        let protocol = Logitech;
        let mut view = DeviceView {
            path: "x",
            vendor_id: 0x046D,
            product_id: 0xC539,
            usage_page: 0xFF00,
            usage: 0x0002,
        };
        assert!(protocol.matches(&view));
        view.usage_page = 0x0001;
        assert!(!protocol.matches(&view));
    }
}
