//! VAXEE 64-byte feature exchange.
//!
//! The dongle and a cabled mouse answer `0e a5 <cmd> 01 01` on usage page
//! `0xFF05`. The reply echoes the command and leaves the value in byte 5.
//! Command `0x0B` is the level in 5 % steps, `0x10` is the charging flag.

use std::{thread, time::Duration};

use super::{
    DeviceView, VendorDevice, VendorError as Error, VendorProtocol, VendorReading,
    VendorResult as Result, open,
};

const REPORT_LEN: usize = 64;
const BATTERY: u8 = 0x0B;
const CHARGING: u8 = 0x10;
const REPLY_DELAY_MS: u64 = 100;
const RETRY_DELAY_MS: u64 = 300;

pub struct Vaxee;

impl VendorProtocol for Vaxee {
    fn name(&self) -> &'static str {
        "vaxee"
    }

    fn matches(&self, device: &DeviceView<'_>) -> bool {
        device.is_vendor(0x3057) && device.usage_page == 0xFF05
    }

    fn read(&self, api: &hidapi::HidApi, device: &DeviceView<'_>) -> Result<Vec<VendorDevice>> {
        let handle = open(api, device.path)?;

        // A sleeping mouse may ignore the first exchange.
        for attempt in 0..2 {
            if attempt > 0 {
                thread::sleep(Duration::from_millis(RETRY_DELAY_MS));
            }
            let Some(raw) = query(&handle, BATTERY)? else {
                continue;
            };
            // Only raw steps 0..=20 are documented; anything else is not a
            // level and must not be shown as a percentage.
            if raw > 20 {
                return Ok(Vec::new());
            }
            let charging = query(&handle, CHARGING)?.map(|value| value != 0);
            return Ok(VendorReading::new(raw * 5, charging)
                .map(VendorDevice::new)
                .into_iter()
                .collect());
        }
        Ok(Vec::new())
    }
}

fn query(handle: &hidapi::HidDevice, command: u8) -> Result<Option<u8>> {
    let mut request = [0u8; REPORT_LEN];
    request[0] = 0x0E;
    request[1] = 0xA5;
    request[2] = command;
    request[3] = 0x01;
    request[4] = 0x01;
    handle.send_feature_report(&request)?;

    thread::sleep(Duration::from_millis(REPLY_DELAY_MS));

    let mut reply = [0u8; REPORT_LEN];
    reply[0] = 0x0E;
    let read = handle.get_feature_report(&mut reply)?;
    if read == 0 {
        return Ok(None);
    }
    parse_response(&reply[..read], command)
}

/// Parses one feature reply and enforces the command echo.
///
/// # Errors
///
/// Returns a protocol error for a truncated frame.
pub fn parse_response(data: &[u8], command: u8) -> Result<Option<u8>> {
    if data.len() < 6 {
        return Err(Error::Protocol(format!(
            "VAXEE reply is {} bytes, expected at least 6",
            data.len()
        )));
    }
    if data[0] != 0x0E || data[1] != 0xA5 || data[2] != command {
        return Ok(None);
    }
    Ok(Some(data[5]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_battery_step() {
        let reply = [0x0E, 0xA5, 0x0B, 0x01, 0x01, 0x0C];
        assert_eq!(parse_response(&reply, BATTERY).expect("valid"), Some(12));
    }

    #[test]
    fn refuses_a_stale_command_echo() {
        let reply = [0x0E, 0xA5, 0x10, 0x01, 0x01, 0x01];
        assert_eq!(parse_response(&reply, BATTERY).expect("valid"), None);
    }

    #[test]
    fn five_percent_steps_are_valid() {
        assert_eq!(
            VendorReading::new(20 * 5, None).map(|r| r.percent),
            Some(100)
        );
        assert_eq!(VendorReading::new(21 * 5, None), None);
    }

    #[test]
    fn matches_the_vaxee_vendor_page_only() {
        let protocol = Vaxee;
        let mut view = DeviceView {
            path: "x",
            vendor_id: 0x3057,
            product_id: 0x2001,
            usage_page: 0xFF05,
            usage: 0x0001,
        };
        assert!(protocol.matches(&view));
        view.vendor_id = 0x3058;
        assert!(!protocol.matches(&view));
    }
}
