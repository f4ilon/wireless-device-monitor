//! SteelSeries wireless battery protocols.

use super::{
    DeviceView, VendorDevice, VendorError as Error, VendorProtocol, VendorReading,
    VendorResult as Result, open,
};

const LEN: usize = 65;
const TIMEOUT_MS: i32 = 250;

pub struct SteelSeries;

impl VendorProtocol for SteelSeries {
    fn name(&self) -> &'static str {
        "steelseries"
    }

    fn matches(&self, device: &DeviceView<'_>) -> bool {
        device.is_vendor(0x1038) && matches!(device.usage_page, 0xFFC0 | 0xFF00)
    }

    fn read(&self, api: &hidapi::HidApi, device: &DeviceView<'_>) -> Result<Vec<VendorDevice>> {
        let mut handle = open(api, device.path)?;

        if let Some(reading) = exchange(&mut handle, 0xD2)? {
            return Ok(vec![VendorDevice::new(reading)]);
        }
        // Rival 3 Wireless uses the `AA 01` exchange.
        Ok(exchange_rival(&mut handle)?
            .map(VendorDevice::new)
            .into_iter()
            .collect())
    }
}

fn exchange(handle: &mut hidapi::HidDevice, opcode: u8) -> Result<Option<VendorReading>> {
    let mut request = [0u8; LEN];
    request[1] = opcode;
    handle.write(&request)?;

    let mut response = [0u8; LEN];
    let read = handle.read_timeout(&mut response, TIMEOUT_MS)?;
    if read == 0 {
        return Ok(None);
    }
    parse_aerox(&response[..read])
}

fn exchange_rival(handle: &mut hidapi::HidDevice) -> Result<Option<VendorReading>> {
    let mut request = [0u8; LEN];
    request[1] = 0xAA;
    request[2] = 0x01;
    handle.write(&request)?;

    let mut response = [0u8; LEN];
    let read = handle.read_timeout(&mut response, TIMEOUT_MS)?;
    if read == 0 {
        return Ok(None);
    }
    parse_rival(&response[..read])
}

/// Parses `D2 <b>`: charging in bit 7, level `1..21` in 5% steps.
pub fn parse_aerox(data: &[u8]) -> Result<Option<VendorReading>> {
    let start = data
        .iter()
        .position(|byte| *byte == 0xD2)
        .ok_or_else(|| Error::Protocol("SteelSeries reply does not contain D2".into()))?;
    let value = *data
        .get(start + 1)
        .ok_or_else(|| Error::Protocol("SteelSeries reply has no level byte".into()))?;
    if value == 0 {
        return Ok(None);
    }
    let charging = Some(value & 0x80 != 0);
    let code = value & 0x7F;
    let percent = if code == 0 {
        return Ok(None);
    } else if code <= 21 {
        (code - 1) * 5
    } else if code <= 100 {
        code
    } else {
        return Ok(None);
    };
    Ok(VendorReading::new(percent, charging))
}

/// Parses the two documented Rival reply shapes.
pub fn parse_rival(data: &[u8]) -> Result<Option<VendorReading>> {
    let start = data.iter().position(|byte| *byte == 0xAA).unwrap_or(0);
    if data.len() >= start + 4 && data[start] == 0xAA {
        let level = data[start + 1];
        if level <= 100 {
            let charging = Some(data[start + 3] != 0);
            return Ok(VendorReading::new(level, charging));
        }
    }
    if data.len() >= 3 {
        let level = data[0];
        if level <= 100 && data[2] <= 1 {
            return Ok(VendorReading::new(level, Some(data[2] != 0)));
        }
    }
    Err(Error::Protocol("unrecognised SteelSeries reply".into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_documented_aerox_capture() {
        let reading = parse_aerox(&[0xD2, 0x14]).expect("valid").expect("level");
        assert_eq!(reading.percent, 95);
        assert_eq!(reading.charging, Some(false));
    }

    #[test]
    fn zero_level_means_sleep() {
        assert_eq!(parse_aerox(&[0xD2, 0x00]).expect("valid"), None);
    }

    #[test]
    fn parses_charging_bit() {
        let reading = parse_aerox(&[0xD2, 0x84]).expect("valid").expect("level");
        assert_eq!(reading.percent, 15);
        assert_eq!(reading.charging, Some(true));
    }

    #[test]
    fn parses_rival_shapes() {
        let reading = parse_rival(&[0xAA, 50, 0, 1])
            .expect("valid")
            .expect("level");
        assert_eq!(reading.percent, 50);
        assert_eq!(reading.charging, Some(true));
        let compact = parse_rival(&[40, 0, 0]).expect("valid").expect("level");
        assert_eq!(compact.percent, 40);
    }
}
