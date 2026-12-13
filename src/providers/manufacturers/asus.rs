//! ASUS ROG battery command `12 07`.

use super::{
    DeviceView, VendorDevice, VendorError as Error, VendorProtocol, VendorReading,
    VendorResult as Result, open,
};

const TIMEOUT_MS: i32 = 250;

pub struct Asus;

impl VendorProtocol for Asus {
    fn name(&self) -> &'static str {
        "asus_rog"
    }

    fn matches(&self, device: &DeviceView<'_>) -> bool {
        device.is_vendor(0x0B05) && matches!(device.usage_page, 0xFF00 | 0xFF01 | 0xFF02 | 0xFFFF)
    }

    fn read(&self, api: &hidapi::HidApi, device: &DeviceView<'_>) -> Result<Vec<VendorDevice>> {
        let handle = open(api, device.path)?;
        let request = build_request(device);
        if handle.send_feature_report(&request).is_err() {
            handle.write(&request)?;
        }

        let mut response = [0u8; 65];
        let read = handle.read_timeout(&mut response, TIMEOUT_MS)?;
        if read == 0 {
            return Ok(Vec::new());
        }
        Ok(parse_response(&response[..read])?
            .map(VendorDevice::new)
            .into_iter()
            .collect())
    }
}

#[must_use]
pub fn build_request(device: &DeviceView<'_>) -> Vec<u8> {
    // Harpe II receiver collections use report id 3; most others report 0.
    if device.usage_page == 0xFF01 && device.usage == 0x0003 {
        let mut request = vec![0u8; 64];
        request[..3].copy_from_slice(&[0x03, 0x12, 0x07]);
        request
    } else {
        let mut request = vec![0u8; 65];
        request[..3].copy_from_slice(&[0x00, 0x12, 0x07]);
        request
    }
}

/// Parses a reply containing the `12 07` echo.
pub fn parse_response(data: &[u8]) -> Result<Option<VendorReading>> {
    let Some(echo) = data.windows(2).position(|window| window == [0x12, 0x07]) else {
        return Err(Error::Protocol("ASUS reply has no 12 07 echo".into()));
    };
    let level_index = echo + 4;
    let charging_index = echo + 9;
    let Some(&level) = data.get(level_index) else {
        return Err(Error::Protocol("ASUS reply is too short".into()));
    };
    if level == 0xFF && data.get(level_index + 1) == Some(&0xAA) {
        return Ok(None);
    }
    if level > 100 {
        return Ok(None);
    }
    let charging = data.get(charging_index).map(|value| *value != 0);
    if level == 0 && charging != Some(true) {
        return Ok(None);
    }
    Ok(VendorReading::new(level, charging))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_harpe_receiver_example() {
        let mut reply = [0u8; 64];
        reply[..10].copy_from_slice(&[0x03, 0x12, 0x07, 0x00, 0x00, 0x35, 0x02, 0x14, 0xFD, 0x0E]);
        let reading = parse_response(&reply).expect("valid").expect("level");
        assert_eq!(reading.percent, 53);
        assert_eq!(reading.charging, Some(false));
    }

    #[test]
    fn standby_zero_is_not_an_empty_battery() {
        let mut reply = [0u8; 64];
        reply[..9].copy_from_slice(&[0x03, 0x12, 0x07, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00]);
        assert_eq!(parse_response(&reply).expect("valid"), None);
    }

    #[test]
    fn unknown_command_is_rejected() {
        let mut reply = [0u8; 64];
        reply[..4].copy_from_slice(&[0x03, 0xFF, 0xAA, 0x00]);
        assert!(parse_response(&reply).is_err());
    }
}
