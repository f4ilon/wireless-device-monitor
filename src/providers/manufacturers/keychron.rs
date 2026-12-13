//! Keychron `b3 06` status exchange.
//!
//! Keychron receivers expose a vendor collection (`ffc1:0001`) on interface 4
//! (interface 1 on the Link-KM/Nape Pro). A 64-byte feature report
//! `b3 06 00 ...` is answered by an input report `b4 06`; byte 20 keeps the
//! level in its low seven bits and the charging flag in bit 7.

use super::{
    DeviceView, VendorDevice, VendorError as Error, VendorProtocol, VendorReading,
    VendorResult as Result, open,
};

const REPORT_LEN: usize = 64;
const TIMEOUT_MS: i32 = 250;
const LEVEL_INDEX: usize = 20;

/// Ultra-Link 8K, its cable and the Nape Pro (Link-KM).
const DEVICES: &[(u16, u16)] = &[(0x3434, 0xD028), (0x3434, 0xD048), (0x3434, 0xD026)];

pub struct Keychron;

impl VendorProtocol for Keychron {
    fn name(&self) -> &'static str {
        "keychron"
    }

    fn matches(&self, device: &DeviceView<'_>) -> bool {
        DEVICES.iter().any(|(vid, pid)| device.is(*vid, *pid))
            && device.usage_page == 0xFFC1
            && device.usage == 0x0001
    }

    fn read(&self, api: &hidapi::HidApi, device: &DeviceView<'_>) -> Result<Vec<VendorDevice>> {
        let handle = open(api, device.path)?;
        let request = build_request();

        // Most receivers answer the feature report; some accept the identical
        // frame only as an output report.
        if handle.send_feature_report(&request).is_err() {
            handle.write(&request)?;
        }

        let mut reply = [0u8; REPORT_LEN];
        let read = handle.read_timeout(&mut reply, TIMEOUT_MS)?;
        if read == 0 {
            return Ok(Vec::new());
        }
        Ok(parse_response(&reply[..read])?
            .map(VendorDevice::new)
            .into_iter()
            .collect())
    }
}

#[must_use]
pub fn build_request() -> [u8; REPORT_LEN] {
    let mut request = [0u8; REPORT_LEN];
    request[0] = 0xB3;
    request[1] = 0x06;
    request
}

/// Parses a `b4 06` reply.
///
/// # Errors
///
/// Returns a protocol error for a truncated frame.
pub fn parse_response(data: &[u8]) -> Result<Option<VendorReading>> {
    if data.len() <= LEVEL_INDEX {
        return Err(Error::Protocol(format!(
            "Keychron reply is {} bytes, expected at least {}",
            data.len(),
            LEVEL_INDEX + 1
        )));
    }
    if data[0] != 0xB4 || data[1] != 0x06 {
        return Ok(None);
    }
    let value = data[LEVEL_INDEX];
    let level = value & 0x7F;
    if level > 100 {
        return Ok(None);
    }
    Ok(VendorReading::new(level, Some(value & 0x80 != 0)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reply(value: u8) -> [u8; 64] {
        let mut frame = [0u8; 64];
        frame[0] = 0xB4;
        frame[1] = 0x06;
        frame[LEVEL_INDEX] = value;
        frame
    }

    #[test]
    fn parses_level_and_charging() {
        let reading = parse_response(&reply(0xE3)).expect("valid").expect("level");
        assert_eq!(reading.percent, 99);
        assert_eq!(reading.charging, Some(true));

        let reading = parse_response(&reply(0x63)).expect("valid").expect("level");
        assert_eq!(reading.percent, 99);
        assert_eq!(reading.charging, Some(false));
    }

    #[test]
    fn refuses_levels_above_100() {
        assert_eq!(parse_response(&reply(0x7F)).expect("valid"), None);
    }

    #[test]
    fn ignores_unrelated_reports() {
        let mut frame = reply(0x50);
        frame[1] = 0x07;
        assert_eq!(parse_response(&frame).expect("valid"), None);
    }
}
