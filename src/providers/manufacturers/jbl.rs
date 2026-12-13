//! JBL Quantum wireless headsets (HIDV1 family).
//!
//! The receiver answers two numbered one-byte feature reports: `0x68` is the
//! link state (1 = headset on) and `0x49` is the level in 5 % steps. There is
//! no charging byte, so the state stays unknown instead of being guessed.

use super::{
    DeviceView, VendorDevice, VendorProtocol, VendorReading, VendorResult as Result, open,
};

const LINK_FEATURE: u8 = 0x68;
const BATTERY_FEATURE: u8 = 0x49;
const MAX_STEP: u8 = 20;

const DEVICES: &[(u16, u16)] = &[
    (0x0ECB, 0x206B), // Quantum 350 Wireless
    (0x0ECB, 0x2115), // Quantum 360
    (0x0ECB, 0x205C), // Quantum 610
    (0x0ECB, 0x2069), // Quantum 810
];

pub struct Jbl;

impl VendorProtocol for Jbl {
    fn name(&self) -> &'static str {
        "jbl_quantum"
    }

    fn matches(&self, device: &DeviceView<'_>) -> bool {
        DEVICES.iter().any(|(vid, pid)| device.is(*vid, *pid))
    }

    fn read(&self, api: &hidapi::HidApi, device: &DeviceView<'_>) -> Result<Vec<VendorDevice>> {
        let handle = open(api, device.path)?;

        if read_feature(&handle, LINK_FEATURE)? == Some(0) {
            // The headset is off; the dongle keeps repeating the last level.
            return Ok(Vec::new());
        }
        let Some(code) = read_feature(&handle, BATTERY_FEATURE)? else {
            return Ok(Vec::new());
        };
        Ok(level_from_code(code)
            .and_then(|percent| VendorReading::new(percent, None))
            .map(VendorDevice::new)
            .into_iter()
            .collect())
    }
}

fn read_feature(handle: &hidapi::HidDevice, report: u8) -> Result<Option<u8>> {
    let mut buffer = [0u8; 2];
    buffer[0] = report;
    let read = handle.get_feature_report(&mut buffer)?;
    if read < 2 {
        return Ok(None);
    }
    Ok(Some(buffer[1]))
}

/// Converts a 5 % step code into a percentage.
#[must_use]
pub fn level_from_code(code: u8) -> Option<u8> {
    (code <= MAX_STEP).then_some(code * 5)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_are_five_percent_each() {
        assert_eq!(level_from_code(0), Some(0));
        assert_eq!(level_from_code(12), Some(60));
        assert_eq!(level_from_code(20), Some(100));
        assert_eq!(level_from_code(21), None);
    }

    #[test]
    fn only_quantum_receivers_match() {
        let protocol = Jbl;
        let mut view = DeviceView {
            path: "x",
            vendor_id: 0x0ECB,
            product_id: 0x206B,
            usage_page: 0x0001,
            usage: 0x0000,
        };
        assert!(protocol.matches(&view));
        view.product_id = 0x2088; // Quantum 910 pushes events instead.
        assert!(!protocol.matches(&view));
    }
}
