//! NZXT Lift Elite Wireless telemetry.
//!
//! NZXT CAM asks for property `0xb0` with `4e 02 81 00 b0` and reads the
//! answer `4e 02 97` about 25 ms later: percent in bytes 17–18 (little-endian)
//! and the charging bit in byte 22. The same exchange works on the dongle and
//! on the cable.

use super::{
    DeviceView, VendorDevice, VendorError as Error, VendorProtocol, VendorReading,
    VendorResult as Result, open,
};

const REPORT_LEN: usize = 64;
const TIMEOUT_MS: i32 = 250;
const ANSWER: u8 = 0x97;

const DEVICES: &[(u16, u16)] = &[(0x1E71, 0x2101), (0x1E71, 0x2129)];

pub struct Nzxt;

impl VendorProtocol for Nzxt {
    fn name(&self) -> &'static str {
        "nzxt"
    }

    fn matches(&self, device: &DeviceView<'_>) -> bool {
        DEVICES.iter().any(|(vid, pid)| device.is(*vid, *pid))
            && device.usage_page == 0xFFCA
            && device.usage == 0x0001
    }

    fn read(&self, api: &hidapi::HidApi, device: &DeviceView<'_>) -> Result<Vec<VendorDevice>> {
        let handle = open(api, device.path)?;
        handle.write(&build_request())?;

        // The receiver acknowledges with `4e e5` before the telemetry answer.
        let mut reply = [0u8; REPORT_LEN];
        for _ in 0..4 {
            let read = handle.read_timeout(&mut reply, TIMEOUT_MS)?;
            if read == 0 {
                return Ok(Vec::new());
            }
            let frame = &reply[..read];
            if frame.len() > 2 && frame[0] == 0x4E && frame[2] == ANSWER {
                return Ok(parse_response(frame)?
                    .map(VendorDevice::new)
                    .into_iter()
                    .collect());
            }
        }
        Ok(Vec::new())
    }
}

#[must_use]
pub fn build_request() -> [u8; REPORT_LEN] {
    let mut request = [0u8; REPORT_LEN];
    request[..5].copy_from_slice(&[0x4E, 0x02, 0x81, 0x00, 0xB0]);
    request
}

/// Parses the `4e 02 97` telemetry answer.
///
/// # Errors
///
/// Returns a protocol error for a truncated frame.
pub fn parse_response(data: &[u8]) -> Result<Option<VendorReading>> {
    if data.len() < 23 {
        return Err(Error::Protocol(format!(
            "NZXT reply is {} bytes, expected at least 23",
            data.len()
        )));
    }
    if data[0] != 0x4E || data[2] != ANSWER {
        return Ok(None);
    }
    let level = u16::from_le_bytes([data[17], data[18]]);
    let Ok(level) = u8::try_from(level) else {
        return Ok(None);
    };
    if level > 100 {
        return Ok(None);
    }
    Ok(VendorReading::new(level, Some(data[22] & 0x01 != 0)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reply(level: u16, charging: bool) -> [u8; 64] {
        let mut frame = [0u8; 64];
        frame[..3].copy_from_slice(&[0x4E, 0x02, 0x97]);
        frame[8..10].copy_from_slice(&4093u16.to_le_bytes());
        frame[17..19].copy_from_slice(&level.to_le_bytes());
        frame[22] = u8::from(charging);
        frame
    }

    #[test]
    fn parses_telemetry() {
        let reading = parse_response(&reply(84, true))
            .expect("valid")
            .expect("level");
        assert_eq!(reading.percent, 84);
        assert_eq!(reading.charging, Some(true));
    }

    #[test]
    fn refuses_out_of_range_level() {
        assert_eq!(parse_response(&reply(101, false)).expect("valid"), None);
        assert_eq!(parse_response(&reply(0x0100, false)).expect("valid"), None);
    }

    #[test]
    fn ignores_other_answers() {
        let mut frame = reply(77, false);
        frame[2] = 0x96;
        assert_eq!(parse_response(&frame).expect("valid"), None);
    }
}
