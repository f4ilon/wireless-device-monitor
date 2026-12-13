//! MCHOSE G7 (YJX-CHIP) battery exchange.
//!
//! A 65-byte output report starting `00 55 30 a5 0b 2e 01 01 01` is answered
//! by an input report starting `aa 30`; byte 8 is the level and byte 9 the
//! charging flag. The same exchange works on the dongle and on the cable.

use super::{
    DeviceView, VendorDevice, VendorError as Error, VendorProtocol, VendorReading,
    VendorResult as Result, open,
};

const REPORT_LEN: usize = 65;
const TIMEOUT_MS: i32 = 250;

pub struct MchoseG7;

impl VendorProtocol for MchoseG7 {
    fn name(&self) -> &'static str {
        "mchose_g7"
    }

    fn matches(&self, device: &DeviceView<'_>) -> bool {
        device.is(0xA8A5, 0x2255) && device.usage_page == 0xFF01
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
    request[..9].copy_from_slice(&[0x00, 0x55, 0x30, 0xA5, 0x0B, 0x2E, 0x01, 0x01, 0x01]);
    request
}

/// Parses the `aa 30` reply; only the header is relied on because byte 3
/// differs between the dongle and the cable.
///
/// # Errors
///
/// Returns a protocol error for a truncated frame.
pub fn parse_response(data: &[u8]) -> Result<Option<VendorReading>> {
    let Some(start) = data.windows(2).position(|window| window == [0xAA, 0x30]) else {
        return Ok(None);
    };
    if data.len() < start + 10 {
        return Err(Error::Protocol("MCHOSE G7 reply is too short".into()));
    }
    let level = data[start + 8];
    if level > 100 {
        return Ok(None);
    }
    Ok(VendorReading::new(level, Some(data[start + 9] != 0)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_matches_capture() {
        let request = build_request();
        assert_eq!(
            &request[..9],
            &[0x00, 0x55, 0x30, 0xA5, 0x0B, 0x2E, 0x01, 0x01, 0x01]
        );
    }

    #[test]
    fn parses_captured_reply() {
        let reply = [
            0x00, 0xAA, 0x30, 0xA5, 0x0B, 0x0A, 0x01, 0x01, 0x01, 0x2E, 0x00, 0x00, 0x00,
        ];
        let reading = parse_response(&reply).expect("valid").expect("level");
        assert_eq!(reading.percent, 46);
        assert_eq!(reading.charging, Some(false));
    }

    #[test]
    fn parses_cable_reply() {
        let reply = [0xAA, 0x30, 0xA5, 0x3C, 0x0A, 0x01, 0x01, 0x01, 0x2E, 0x01];
        let reading = parse_response(&reply).expect("valid").expect("level");
        assert_eq!(reading.percent, 46);
        assert_eq!(reading.charging, Some(true));
    }

    #[test]
    fn ignores_unrelated_reports() {
        assert_eq!(
            parse_response(&[0x00, 0x55, 0x30, 0x00]).expect("valid"),
            None
        );
    }
}
