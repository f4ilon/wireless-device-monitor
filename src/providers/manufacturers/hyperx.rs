//! HyperX NGENUITY battery protocols.

use super::{
    DeviceView, VendorDevice, VendorError as Error, VendorProtocol, VendorReading,
    VendorResult as Result, open,
};

const TIMEOUT_MS: i32 = 250;

pub struct HyperX;

impl VendorProtocol for HyperX {
    fn name(&self) -> &'static str {
        "hyperx"
    }

    fn matches(&self, device: &DeviceView<'_>) -> bool {
        device.is_vendor(0x03F0) && matches!(device.usage_page, 0xFF00 | 0xFF13 | 0xFF90)
    }

    fn read(&self, api: &hidapi::HidApi, device: &DeviceView<'_>) -> Result<Vec<VendorDevice>> {
        let mut handle = open(api, device.path)?;

        if device.usage_page == 0xFF00 {
            return exchange(&mut handle, &haste_request(), parse_haste);
        }
        if device.usage_page == 0xFF13 {
            return exchange(&mut handle, &cloud_request(), parse_cloud);
        }
        if device.usage_page == 0xFF90 && device.usage == 0x0303 {
            return exchange(&mut handle, &cloud2_request(), parse_cloud2);
        }
        Ok(Vec::new())
    }
}

fn exchange(
    handle: &mut hidapi::HidDevice,
    request: &[u8],
    parser: fn(&[u8]) -> Result<Option<VendorReading>>,
) -> Result<Vec<VendorDevice>> {
    handle.write(request)?;
    let mut response = [0u8; 64];
    let read = handle.read_timeout(&mut response, TIMEOUT_MS)?;
    if read == 0 {
        return Ok(Vec::new());
    }
    Ok(parser(&response[..read])?
        .map(VendorDevice::new)
        .into_iter()
        .collect())
}

fn haste_request() -> [u8; 64] {
    let mut request = [0u8; 64];
    request[..2].copy_from_slice(&[0x50, 0x02]);
    request
}

fn cloud_request() -> [u8; 62] {
    let mut request = [0u8; 62];
    request[..2].copy_from_slice(&[0x66, 0x89]);
    request
}

fn cloud2_request() -> [u8; 52] {
    let mut request = [0u8; 52];
    request[..4].copy_from_slice(&[0x06, 0xFF, 0xBB, 0x02]);
    request
}

pub fn parse_haste(data: &[u8]) -> Result<Option<VendorReading>> {
    if data.len() < 4 || data[0] != 0x51 || data[1] != 0x02 {
        return Err(Error::Protocol("HyperX Haste reply does not match".into()));
    }
    let level = data[2];
    if level > 100 {
        return Ok(None);
    }
    let charging = match data[3] {
        0 => Some(false),
        1 | 2 => Some(true),
        _ => None,
    };
    Ok(VendorReading::new(level, charging))
}

pub fn parse_cloud(data: &[u8]) -> Result<Option<VendorReading>> {
    if data.len() < 5 || data[0] != 0x66 {
        return Err(Error::Protocol("HyperX Cloud reply does not match".into()));
    }
    if data[1] != 0x89 && data[1] != 0x0D {
        return Ok(None);
    }
    if data[2] == 0 && data[3] == 0 {
        return Ok(None);
    }
    let level = data[4];
    if level > 100 {
        return Ok(None);
    }
    Ok(VendorReading::new(level, None))
}

pub fn parse_cloud2(data: &[u8]) -> Result<Option<VendorReading>> {
    if data.len() < 8 || data[0] != 0x06 || data[1] != 0xFF || data[2] != 0xBB {
        return Err(Error::Protocol(
            "HyperX Cloud II reply does not match".into(),
        ));
    }
    if data[3] != 0x02 {
        return Ok(None);
    }
    let level = data[7];
    if level > 100 {
        return Ok(None);
    }
    Ok(VendorReading::new(level, None))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_haste_reply() {
        let reading = parse_haste(&[0x51, 0x02, 64, 1, 0, 0, 0x0E, 0x0F])
            .expect("valid")
            .expect("level");
        assert_eq!(reading.percent, 64);
        assert_eq!(reading.charging, Some(true));
    }

    #[test]
    fn parses_cloud_reply() {
        let reading = parse_cloud(&[0x66, 0x89, 0x0E, 0xD7, 0x30])
            .expect("valid")
            .expect("level");
        assert_eq!(reading.percent, 48);
    }

    #[test]
    fn rejects_out_of_range() {
        assert_eq!(parse_haste(&[0x51, 0x02, 200, 0]).expect("valid"), None);
    }
}
