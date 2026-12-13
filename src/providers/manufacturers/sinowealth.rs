//! Sinowealth feature-report mailbox used by Glorious, WLmouse, Lamzu and
//! MCHOSE A5 mice.
//!
//! A 65-byte feature report (report id `0`) carries `DevSel 0x02`,
//! `CmdType 0x02` and `Func 0x83`. The receiver answers in the same feature
//! buffer about 100 ms later; the reply starts with a status byte (`0xA1`
//! awake, `0xA2` waking, `0xA4` asleep), echoes `0x83`, then carries the
//! charging byte and the percentage.

use std::{thread, time::Duration};

use super::{
    DeviceView, VendorDevice, VendorError as Error, VendorProtocol, VendorResult as Result, open,
};

const REPORT_LEN: usize = 65;
const WAIT_MS: u64 = 100;
const FUNCTION: u8 = 0x83;
const AWAKE: u8 = 0xA1;

/// Wireless ids of mice that use the Sinowealth mailbox.
const DEVICES: &[(u16, u16)] = &[
    // Glorious Model O/O-/D/D- Wireless.
    (0x258A, 0x2022),
    (0x258A, 0x2023),
    (0x258A, 0x2024),
    (0x258A, 0x2025),
    // WLmouse Beast X family, Sword X.
    (0x36A7, 0xA887),
    (0x36A7, 0xA868),
    (0x36A7, 0xA856),
    (0x36A7, 0xA860),
    (0x36A7, 0xA880),
    (0x36A7, 0xA881),
    (0x36A7, 0xA861),
    (0x36A7, 0xA878),
    // Lamzu Maya X.
    (0x373E, 0x001E),
    (0x373E, 0x001C),
];

pub struct Sinowealth;

impl VendorProtocol for Sinowealth {
    fn name(&self) -> &'static str {
        "sinowealth"
    }

    fn matches(&self, device: &DeviceView<'_>) -> bool {
        DEVICES.iter().any(|(vid, pid)| device.is(*vid, *pid)) && device.usage_page == 0xFFFF
    }

    fn read(&self, api: &hidapi::HidApi, device: &DeviceView<'_>) -> Result<Vec<VendorDevice>> {
        let handle = open(api, device.path)?;
        let request = build_request();
        handle.send_feature_report(&request)?;

        // The receiver needs a moment to fetch the value over the RF link.
        thread::sleep(Duration::from_millis(WAIT_MS));

        let mut reply = [0u8; REPORT_LEN];
        let read = handle.get_feature_report(&mut reply)?;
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
    request[3] = 0x02; // DevSel: wireless
    request[4] = 0x02; // CmdType: battery
    request[6] = FUNCTION;
    request
}

/// Parses the feature buffer; only a positively awake reply is a level.
///
/// # Errors
///
/// Returns a protocol error for a truncated frame.
pub fn parse_response(
    data: &[u8],
) -> Result<Option<crate::providers::manufacturers::VendorReading>> {
    if data.len() < 9 {
        return Err(Error::Protocol(format!(
            "Sinowealth reply is {} bytes, expected at least 9",
            data.len()
        )));
    }
    // A reply without the echoed function byte comes from another application
    // writing the shared feature mailbox (lighting frames and the like).
    if data[6] != FUNCTION || data[1] != AWAKE {
        return Ok(None);
    }
    let level = data[8];
    if level > 100 {
        return Ok(None);
    }
    Ok(super::VendorReading::new(level, Some(data[7] != 0)))
}

#[cfg(test)]
mod tests {
    use super::*;

    const WLMOUSE_MAX: [u8; 12] = [
        0x00, 0xA1, 0x00, 0x02, 0x02, 0x00, 0x83, 0x01, 0x60, 0x00, 0x00, 0x00,
    ];

    #[test]
    fn request_matches_documented_frame() {
        let request = build_request();
        assert_eq!(request.len(), 65);
        assert_eq!(&request[..7], &[0x00, 0x00, 0x00, 0x02, 0x02, 0x00, 0x83]);
    }

    #[test]
    fn parses_wlmouse_capture() {
        let reading = parse_response(&WLMOUSE_MAX)
            .expect("valid frame")
            .expect("level");
        assert_eq!(reading.percent, 96);
        assert_eq!(reading.charging, Some(true));
    }

    #[test]
    fn ignores_asleep_reply() {
        let mut frame = WLMOUSE_MAX;
        frame[1] = 0xA4;
        assert_eq!(parse_response(&frame).expect("valid"), None);
    }

    #[test]
    fn ignores_another_apps_mailbox_frame() {
        let frame = [0x00, 0xA1, 0x00, 0x02, 0x08, 0x02, 0x00, 0x01, 0xFF, 0x00];
        assert_eq!(parse_response(&frame).expect("valid"), None);
    }

    #[test]
    fn matches_only_the_vendor_page() {
        let protocol = Sinowealth;
        let mut view = DeviceView {
            path: "x",
            vendor_id: 0x36A7,
            product_id: 0xA880,
            usage_page: 0xFFFF,
            usage: 0x0000,
        };
        assert!(protocol.matches(&view));
        view.usage_page = 0xFFA0;
        assert!(!protocol.matches(&view));
    }
}
