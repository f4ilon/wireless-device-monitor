//! Razer 90-byte battery protocol.

use super::{
    DeviceView, VendorDevice, VendorError as Error, VendorProtocol, VendorReading,
    VendorResult as Result, open,
};

const REPORT_LEN: usize = 90;
const TIMEOUT_MS: i32 = 250;

pub struct Razer;

impl VendorProtocol for Razer {
    fn name(&self) -> &'static str {
        "razer"
    }

    fn matches(&self, device: &DeviceView<'_>) -> bool {
        device.is_vendor(0x1532) && matches!(device.usage_page, 0xFF00 | 0x0001 | 0x000C)
    }

    fn read(&self, api: &hidapi::HidApi, device: &DeviceView<'_>) -> Result<Vec<VendorDevice>> {
        let mut handle = open(api, device.path)?;

        let level = query(&mut handle, 0x80)?;
        let Some(raw) = level else {
            return Ok(Vec::new());
        };
        let percent = u8::try_from((u32::from(raw) * 100 / 255).min(100)).unwrap_or(100);
        let charging = query(&mut handle, 0x84)?.map(|value| value != 0);
        Ok(VendorReading::new(percent, charging)
            .map(VendorDevice::new)
            .into_iter()
            .collect())
    }
}

fn query(handle: &mut hidapi::HidDevice, command: u8) -> Result<Option<u8>> {
    let request = build_request(command);
    if handle.send_feature_report(&request).is_err() {
        handle.write(&request)?;
    }

    let mut buffer = [0u8; REPORT_LEN];
    let read = handle.read_timeout(&mut buffer, TIMEOUT_MS)?;
    if read == 0 {
        return Ok(None);
    }
    parse_response(&buffer[..read], command)
}

#[must_use]
pub fn build_request(command: u8) -> [u8; REPORT_LEN] {
    let mut report = [0u8; REPORT_LEN];
    report[1] = 0x1F; // default mouse transaction id
    report[4] = 0x02; // protocol type
    report[5] = 0x02; // data size
    report[6] = 0x07; // power class
    report[7] = command;
    report[88] = crc(&report);
    report
}

fn crc(report: &[u8]) -> u8 {
    report[2..88].iter().fold(0, |crc, byte| crc ^ byte)
}

/// Parses a Razer reply, returning `arguments[1]`.
///
/// # Errors
///
/// Returns a protocol error for a truncated or mismatched reply.
pub fn parse_response(data: &[u8], command: u8) -> Result<Option<u8>> {
    if data.len() < REPORT_LEN {
        return Err(Error::Protocol(format!(
            "Razer reply is {} bytes, expected {REPORT_LEN}",
            data.len()
        )));
    }
    if data[0] != 0x02 {
        return Ok(None);
    }
    if data[6] != 0x07 || data[7] != command {
        return Err(Error::Protocol("Razer reply does not match request".into()));
    }
    Ok(Some(data[9]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_has_valid_crc() {
        let request = build_request(0x80);
        assert_eq!(crc(&request), request[88]);
        assert_eq!(request[6], 0x07);
        assert_eq!(request[7], 0x80);
    }

    #[test]
    fn parses_documented_deathadder_reply() {
        let mut reply = [0u8; REPORT_LEN];
        reply[0] = 0x02;
        reply[1] = 0x1F;
        reply[5] = 0x02;
        reply[6] = 0x07;
        reply[7] = 0x80;
        reply[9] = 0xAB;
        assert_eq!(parse_response(&reply, 0x80).expect("valid"), Some(0xAB));
    }

    #[test]
    fn ignores_non_success_status() {
        let mut reply = [0u8; REPORT_LEN];
        reply[0] = 0x04;
        assert_eq!(parse_response(&reply, 0x80).expect("valid"), None);
    }

    #[test]
    fn rejected_reply_is_an_error() {
        let mut reply = [0u8; REPORT_LEN];
        reply[0] = 0x02;
        reply[6] = 0x07;
        reply[7] = 0x84;
        assert!(parse_response(&reply, 0x80).is_err());
    }
}
