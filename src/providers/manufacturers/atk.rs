//! ATK V75X keyboard battery exchange.
//!
//! Output report `0x04` carries a little-endian request id, command `0x1A`
//! and zeroes on the `FF1C:0092` collection. The reply echoes the id and
//! command; level and charge state sit in payload bytes 7 and 8.

use super::{
    DeviceView, VendorDevice, VendorError as Error, VendorProtocol, VendorReading,
    VendorResult as Result, open,
};

const REPORT_LEN: usize = 32;
const REPORT_ID: u8 = 0x04;
const COMMAND: u8 = 0x1A;
const REQUEST_ID: u16 = 0x7B01;
const TIMEOUT_MS: i32 = 250;

const DEVICES: &[(u16, u16)] = &[(0x320F, 0x5088), (0x320F, 0x5055)];

pub struct AtkKeyboard;

impl VendorProtocol for AtkKeyboard {
    fn name(&self) -> &'static str {
        "atk_keyboard"
    }

    fn matches(&self, device: &DeviceView<'_>) -> bool {
        DEVICES.iter().any(|(vid, pid)| device.is(*vid, *pid))
            && device.usage_page == 0xFF1C
            && device.usage == 0x0092
    }

    fn read(&self, api: &hidapi::HidApi, device: &DeviceView<'_>) -> Result<Vec<VendorDevice>> {
        let handle = open(api, device.path)?;
        handle.write(&build_request())?;

        let mut reply = [0u8; 64];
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
    request[0] = REPORT_ID;
    request[1..3].copy_from_slice(&REQUEST_ID.to_le_bytes());
    request[3] = COMMAND;
    request
}

/// Parses the echoed reply; ids and the command must match exactly.
///
/// # Errors
///
/// Returns a protocol error for a truncated frame.
pub fn parse_response(data: &[u8]) -> Result<Option<VendorReading>> {
    if data.len() < 10 {
        return Err(Error::Protocol(format!(
            "ATK reply is {} bytes, expected at least 10",
            data.len()
        )));
    }
    if data[0] != REPORT_ID || data[1..3] != REQUEST_ID.to_le_bytes() || data[3] != COMMAND {
        return Ok(None);
    }
    if data[4..8].iter().any(|byte| *byte != 0) {
        return Ok(None);
    }
    let level = data[8];
    if level > 100 {
        return Ok(None);
    }
    let charging = match data[9] {
        0 => Some(false),
        1 | 2 => Some(true),
        _ => None,
    };
    Ok(VendorReading::new(level, charging))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_matches_captured_header() {
        let request = build_request();
        assert_eq!(&request[..8], &[0x04, 0x01, 0x7B, 0x1A, 0, 0, 0, 0]);
    }

    #[test]
    fn parses_captured_reply() {
        let reply = [0x04, 0x01, 0x7B, 0x1A, 0, 0, 0, 0, 0x3E, 0x00];
        let reading = parse_response(&reply).expect("valid").expect("level");
        assert_eq!(reading.percent, 62);
        assert_eq!(reading.charging, Some(false));
    }

    #[test]
    fn rejects_an_unknown_request_id() {
        let reply = [0x04, 0x01, 0x7C, 0x1A, 0, 0, 0, 0, 0x3E, 0x00];
        assert_eq!(parse_response(&reply).expect("valid"), None);
    }

    #[test]
    fn parses_charging_reply() {
        let reply = [0x04, 0x01, 0x7B, 0x1A, 0, 0, 0, 0, 0x3C, 0x01];
        let reading = parse_response(&reply).expect("valid").expect("level");
        assert_eq!(reading.percent, 60);
        assert_eq!(reading.charging, Some(true));
    }

    #[test]
    fn rejects_unrelated_or_offset_replies() {
        let mut reply = [0x04, 0x01, 0x7C, 0x1A, 0, 0, 0, 0, 0x3E, 0x00];
        reply[5] = 0x01;
        assert_eq!(parse_response(&reply).expect("valid"), None);
        reply[5] = 0;
        reply[3] = 0x19;
        assert_eq!(parse_response(&reply).expect("valid"), None);
    }
}
