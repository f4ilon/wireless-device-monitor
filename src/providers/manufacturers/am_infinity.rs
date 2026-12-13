//! AM Infinity 8K (Angry Miao) receiver.
//!
//! A zero-payload `0xF7` status poll brings the receiver's 2.4 GHz telemetry
//! up; the charge then arrives in status report `05 ...` at byte 3. No
//! charging state is reported. The exchange is unverified on hardware.

use super::{
    DeviceView, VendorDevice, VendorError as Error, VendorProtocol, VendorReading,
    VendorResult as Result, open,
};

const POLL: [u8; 1] = [0xF7];
const STATUS: u8 = 0x05;
const LEVEL_INDEX: usize = 3;
const TIMEOUT_MS: i32 = 250;

pub struct AmInfinity;

impl VendorProtocol for AmInfinity {
    fn name(&self) -> &'static str {
        "am_infinity"
    }

    fn matches(&self, device: &DeviceView<'_>) -> bool {
        device.is(0x3151, 0x5007)
    }

    fn read(&self, api: &hidapi::HidApi, device: &DeviceView<'_>) -> Result<Vec<VendorDevice>> {
        let handle = open(api, device.path)?;
        handle.write(&POLL)?;

        let mut reply = [0u8; 64];
        for _ in 0..4 {
            let read = handle.read_timeout(&mut reply, TIMEOUT_MS)?;
            if read == 0 {
                return Ok(Vec::new());
            }
            if let Some(reading) = parse_response(&reply[..read])? {
                return Ok(vec![VendorDevice::new(reading)]);
            }
        }
        Ok(Vec::new())
    }
}

/// Parses status report `05`; zero is treated as "no level", not an empty
/// battery.
///
/// # Errors
///
/// Returns a protocol error for a truncated status report.
pub fn parse_response(data: &[u8]) -> Result<Option<VendorReading>> {
    if data.first() != Some(&STATUS) {
        return Ok(None);
    }
    let Some(&level) = data.get(LEVEL_INDEX) else {
        return Err(Error::Protocol(
            "AM Infinity status report is too short".into(),
        ));
    };
    if level == 0 || level > 100 {
        return Ok(None);
    }
    Ok(VendorReading::new(level, None))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_status_report() {
        let reply = [0x05, 0x00, 0x00, 0x64, 0x01, 0x01, 0x01, 0x02];
        let reading = parse_response(&reply).expect("valid").expect("level");
        assert_eq!(reading.percent, 100);
        assert_eq!(reading.charging, None);
    }

    #[test]
    fn zero_is_not_an_empty_battery() {
        let reply = [0x05, 0x00, 0x00, 0x00, 0x01];
        assert_eq!(parse_response(&reply).expect("valid"), None);
    }

    #[test]
    fn ignores_other_reports() {
        assert_eq!(parse_response(&[0x04, 0, 0, 50]).expect("valid"), None);
    }
}
