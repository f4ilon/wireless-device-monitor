//! Compx / Nordic 17-byte battery protocol.

use super::{
    DeviceView, VendorDevice, VendorError as Error, VendorProtocol, VendorReading,
    VendorResult as Result, open,
};

const REPORT_ID: u8 = 0x08;
const COMMAND: u8 = 0x04;
const LENGTH: usize = 17;
const CHECKSUM_TOTAL: u8 = 0x55;
const TIMEOUT_MS: i32 = 250;

/// Known Compx-family dongles and cables. Matching stays exact per PID.
const DEVICES: &[(u16, u16)] = &[
    (0x3554, 0xF505),
    (0x3554, 0xF506),
    (0x3554, 0xF507),
    (0x3554, 0xF508),
    (0x3554, 0xF50D),
    (0x3554, 0xF50F),
    (0x3554, 0xF510),
    (0x3554, 0xF520),
    (0x3554, 0xF523),
    (0x3554, 0xF526),
    (0x3554, 0xF527),
    (0x3554, 0xF53C),
    (0x3554, 0xF54C),
    (0x3554, 0xF54E),
    (0x3554, 0xF54F),
    (0x3554, 0xF55F),
    (0x3554, 0xF58A),
    (0x3554, 0xF58C),
    (0x3554, 0xF5BC),
    (0x3554, 0xFA09),
    (0x3710, 0x3414),
    (0x3710, 0x3510),
    (0x3710, 0x3524),
    (0x3710, 0x5406),
    (0x3710, 0x5502),
    (0x373B, 0x101A),
    (0x373B, 0x101B),
    (0x373B, 0x1085),
    (0x373B, 0x1273),
    (0x373B, 0x1278),
    (0x373B, 0x12A7),
    (0x3770, 0x0100),
    (0x3770, 0x0200),
    (0x14A5, 0xC009),
    (0x14A5, 0xC010),
    (0x1B1C, 0x2B2A),
];

pub struct Compx;

impl VendorProtocol for Compx {
    fn name(&self) -> &'static str {
        "compx"
    }

    fn matches(&self, device: &DeviceView<'_>) -> bool {
        DEVICES.iter().any(|(vid, pid)| device.is(*vid, *pid))
            && device.usage_page == 0xFF02
            && device.usage == 0x0002
    }

    fn read(&self, api: &hidapi::HidApi, device: &DeviceView<'_>) -> Result<Vec<VendorDevice>> {
        let handle = open(api, device.path)?;
        let request = build_request();

        // Most dongles accept an output report; iRocks-style collections only
        // accept a feature report. Try both, never write anything else.
        if handle.write(&request).is_err() {
            handle.send_feature_report(&request)?;
        }

        let mut buffer = [0u8; 64];
        let read = handle.read_timeout(&mut buffer, TIMEOUT_MS)?;
        if read == 0 {
            return Ok(Vec::new());
        }
        let parsed = parse_response(&buffer[..read])?;
        Ok(parsed.into_iter().map(VendorDevice::new).collect())
    }
}

#[must_use]
pub fn build_request() -> [u8; LENGTH] {
    let mut request = [0u8; LENGTH];
    request[0] = REPORT_ID;
    request[1] = COMMAND;
    request[LENGTH - 1] = checksum(&request[..LENGTH - 1]);
    request
}

fn checksum(data: &[u8]) -> u8 {
    let sum: u32 = data.iter().take(16).map(|byte| u32::from(*byte)).sum();
    (u32::from(CHECKSUM_TOTAL).wrapping_sub(sum) & 0xFF) as u8
}

/// Parses a 17-byte response. Accepts header `0x08` or `0x09` (iRocks).
///
/// # Errors
///
/// Returns a protocol error for malformed responses or a bad checksum.
pub fn parse_response(data: &[u8]) -> Result<Option<VendorReading>> {
    if data.len() < LENGTH {
        return Err(Error::Protocol(format!(
            "Compx response is {} bytes, expected {LENGTH}",
            data.len()
        )));
    }
    if data[0] != 0x08 && data[0] != 0x09 {
        return Err(Error::Protocol(format!(
            "unexpected Compx report id 0x{:02X}",
            data[0]
        )));
    }
    if data[1] != COMMAND {
        return Err(Error::Protocol(format!(
            "unexpected Compx command 0x{:02X}",
            data[1]
        )));
    }
    if data[16] != checksum(&data[..16]) {
        return Err(Error::Protocol("Compx checksum mismatch".into()));
    }

    let percent = data[6];
    if percent > 100 {
        return Err(Error::Protocol(format!(
            "Compx level {percent} is out of range"
        )));
    }
    let charging = match data[7] {
        0 => Some(false),
        1 | 2 => Some(true),
        _ => None,
    };
    Ok(VendorReading::new(percent, charging))
}

#[cfg(test)]
mod tests {
    use super::*;

    const CAPTURED: [u8; LENGTH] = [
        0x08, 0x04, 0x00, 0x00, 0x00, 0x02, 0x23, 0x00, 0x0E, 0x94, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x82,
    ];

    #[test]
    fn request_matches_known_frame() {
        assert_eq!(
            build_request(),
            [
                0x08, 0x04, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
                0x00, 0x00, 0x49
            ]
        );
    }

    #[test]
    fn parses_captured_response() {
        let reading = parse_response(&CAPTURED)
            .expect("valid frame")
            .expect("level");
        assert_eq!(reading.percent, 35);
        assert_eq!(reading.charging, Some(false));
    }

    #[test]
    fn accepts_ir_ocks_header() {
        let mut frame = CAPTURED;
        frame[0] = 0x09;
        frame[16] = checksum(&frame[..16]);
        assert_eq!(parse_response(&frame).expect("valid").unwrap().percent, 35);
    }

    #[test]
    fn rejects_broken_checksum() {
        let mut frame = CAPTURED;
        frame[6] = 34;
        assert!(parse_response(&frame).is_err());
    }

    #[test]
    fn rejects_out_of_range_level() {
        let mut frame = CAPTURED;
        frame[6] = 200;
        frame[16] = checksum(&frame[..16]);
        assert!(parse_response(&frame).is_err());
    }

    #[test]
    fn matches_only_vendor_collection() {
        let protocol = Compx;
        let mut view = DeviceView {
            path: "x",
            vendor_id: 0x3554,
            product_id: 0xF53C,
            usage_page: 0xFF02,
            usage: 0x0002,
        };
        assert!(protocol.matches(&view));
        view.usage = 0x0001;
        assert!(!protocol.matches(&view));
    }
}
