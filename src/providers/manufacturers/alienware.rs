//! Alienware Pro Wireless Gaming Keyboard.
//!
//! Alienware Command Center sends a 64-byte feature report `0e a1 00 ...`
//! (report id 0) and reads the answer `0e a1 <level> <state>` from the input
//! stream. The same stream carries unsolicited `0e 05/17/83/...` reports, so
//! only the `a1` command is accepted.

use super::{
    DeviceView, VendorDevice, VendorError as Error, VendorProtocol, VendorReading,
    VendorResult as Result, open,
};

const REPORT_LEN: usize = 65;
const TIMEOUT_MS: i32 = 250;

pub struct Alienware;

impl VendorProtocol for Alienware {
    fn name(&self) -> &'static str {
        "alienware"
    }

    fn matches(&self, device: &DeviceView<'_>) -> bool {
        device.is(0x413C, 0x211D) && device.usage_page == 0xFF00 && device.usage == 0x0001
    }

    fn read(&self, api: &hidapi::HidApi, device: &DeviceView<'_>) -> Result<Vec<VendorDevice>> {
        let handle = open(api, device.path)?;
        handle.send_feature_report(&build_request())?;

        let mut reply = [0u8; 64];
        for _ in 0..4 {
            let read = handle.read_timeout(&mut reply, TIMEOUT_MS)?;
            if read == 0 {
                return Ok(Vec::new());
            }
            let frame = &reply[..read];
            if let Some(reading) = parse_response(frame)? {
                return Ok(vec![VendorDevice::new(reading)]);
            }
        }
        Ok(Vec::new())
    }
}

#[must_use]
pub fn build_request() -> [u8; REPORT_LEN] {
    let mut request = [0u8; REPORT_LEN];
    request[..3].copy_from_slice(&[0x00, 0x0E, 0xA1]);
    request
}

/// Parses an `0e a1` reply.
///
/// # Errors
///
/// Returns a protocol error when the command is present but truncated.
pub fn parse_response(data: &[u8]) -> Result<Option<VendorReading>> {
    let Some(start) = data.windows(2).position(|window| window == [0x0E, 0xA1]) else {
        return Ok(None);
    };
    if data.len() < start + 4 {
        return Err(Error::Protocol("Alienware reply is too short".into()));
    }
    let level = data[start + 2];
    if level > 100 {
        return Ok(None);
    }
    let charging = match data[start + 3] {
        0 => Some(false),
        4 => Some(true),
        _ => None,
    };
    Ok(VendorReading::new(level, charging))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_matches_captured_frame() {
        let request = build_request();
        assert_eq!(&request[..3], &[0x00, 0x0E, 0xA1]);
    }

    #[test]
    fn parses_captured_reply() {
        let reply = [0x00, 0x0E, 0xA1, 0x25, 0x00];
        let reading = parse_response(&reply).expect("valid").expect("level");
        assert_eq!(reading.percent, 37);
        assert_eq!(reading.charging, Some(false));
    }

    #[test]
    fn skips_unsolicited_reports() {
        assert_eq!(parse_response(&[0x0E, 0x05, 0x01]).expect("valid"), None);
        assert_eq!(parse_response(&[0x0E, 0x83, 0x50]).expect("valid"), None);
    }

    #[test]
    fn marks_charging_state() {
        let reply = [0x0E, 0xA1, 0x50, 0x04];
        let reading = parse_response(&reply).expect("valid").expect("level");
        assert_eq!(reading.charging, Some(true));
    }
}
