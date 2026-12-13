//! URX Core75 VIA custom-value read.
//!
//! The dongle exposes the keyboard's VIA raw-HID channel (`ff60:0061`).
//! A 32-byte report-id-0 request `08 00 07 ...` is VIA's custom get for
//! channel 0, value 7; the reply echoes the header and keeps the level in
//! byte 3.

use super::{
    DeviceView, VendorDevice, VendorError as Error, VendorProtocol, VendorReading,
    VendorResult as Result, open,
};

const REPORT_LEN: usize = 32;
const TIMEOUT_MS: i32 = 250;
const HEADER: [u8; 3] = [0x08, 0x00, 0x07];

pub struct Urx;

impl VendorProtocol for Urx {
    fn name(&self) -> &'static str {
        "urx_core75"
    }

    fn matches(&self, device: &DeviceView<'_>) -> bool {
        device.is(0x36B0, 0x3002) && device.usage_page == 0xFF60 && device.usage == 0x0061
    }

    fn read(&self, api: &hidapi::HidApi, device: &DeviceView<'_>) -> Result<Vec<VendorDevice>> {
        let handle = open(api, device.path)?;
        handle.write(&build_request())?;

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
    request[..4].copy_from_slice(&[0x00, HEADER[0], HEADER[1], HEADER[2]]);
    request
}

/// Parses the echoed custom-value reply.
///
/// # Errors
///
/// Returns a protocol error when the header is present but the level is cut off.
pub fn parse_response(data: &[u8]) -> Result<Option<VendorReading>> {
    let Some(start) = data.windows(3).position(|window| window == HEADER) else {
        return Ok(None);
    };
    let Some(&level) = data.get(start + 3) else {
        return Err(Error::Protocol("URX reply is too short".into()));
    };
    if level > 100 {
        return Ok(None);
    }
    Ok(VendorReading::new(level, None))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_matches_captured_header() {
        let request = build_request();
        assert_eq!(&request[..4], &[0x00, 0x08, 0x00, 0x07]);
    }

    #[test]
    fn parses_captured_reply() {
        let reply = [0x00, 0x08, 0x00, 0x07, 0x4C, 0x00];
        let reading = parse_response(&reply).expect("valid").expect("level");
        assert_eq!(reading.percent, 76);
        assert_eq!(reading.charging, None);
    }

    #[test]
    fn ignores_other_replies() {
        assert_eq!(parse_response(&[0xFF, 0x07, 0x00]).expect("valid"), None);
    }
}
