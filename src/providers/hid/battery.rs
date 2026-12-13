//! Standard HID battery pages through the Windows HID parser.
//!
//! `HidP_*` parses the device report descriptor, so no vendor-specific
//! knowledge is needed: the same code reads Battery System
//! (`0x85`/`0x65`), Battery Strength (`0x06`/`0x20`) and the Power Device
//! fallback. Only read-only HID access is used.

use std::ffi::{CString, c_void};

use hidapi::HidApi;
use thiserror::Error;
use windows::Win32::{
    Devices::HumanInterfaceDevice::{
        HIDP_CAPS, HIDP_REPORT_TYPE, HIDP_STATUS_SUCCESS, HIDP_VALUE_CAPS, HidD_FreePreparsedData,
        HidD_GetFeature, HidD_GetPreparsedData, HidP_Feature, HidP_GetCaps, HidP_GetUsageValue,
        HidP_GetValueCaps, HidP_Input, PHIDP_PREPARSED_DATA,
    },
    Foundation::{CloseHandle, GENERIC_READ, GENERIC_WRITE, HANDLE},
    Storage::FileSystem::{
        CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
    },
};
use windows::core::PCWSTR;

/// Battery usages, in priority order.
const BATTERY_USAGES: &[(u16, u16)] = &[(0x0085, 0x0065), (0x0006, 0x0020), (0x0084, 0x0065)];

/// Failure while opening or parsing a HID device.
#[derive(Debug, Error)]
pub enum BatteryReadError {
    #[error("failed to open HID device: {0}")]
    Open(String),
    #[error("HID preparsed data is unavailable")]
    Preparsed,
    #[error("HID capabilities are unavailable")]
    Caps,
}

/// Reads the standard HID battery percentage for one interface path.
///
/// Returns `Ok(None)` when the descriptor has no standard battery usage. Any
/// `Err` means the device could not be opened or parsed and should be retried
/// with backoff.
///
/// # Errors
///
/// Returns [`BatteryReadError`] when the HID handle or its descriptor cannot be
/// opened.
pub fn read_standard_battery(path: &str) -> Result<Option<u8>, BatteryReadError> {
    let handle = open_device(path)?;
    let preparsed = PreparsedData::new(handle.0)?;
    let caps = capabilities(preparsed.0)?;

    if let Some(level) = read_feature(handle.0, preparsed.0, &caps)? {
        return Ok(Some(level));
    }
    read_input(path, preparsed.0, &caps)
}

fn open_device(path: &str) -> Result<DeviceHandle, BatteryReadError> {
    let wide: Vec<u16> = path.encode_utf16().chain(std::iter::once(0)).collect();
    let mut last_error = None;

    // SAFETY: `wide` is a NUL-terminated UTF-16 device interface path.
    for access in [GENERIC_READ.0 | GENERIC_WRITE.0, GENERIC_READ.0] {
        match unsafe {
            CreateFileW(
                PCWSTR::from_raw(wide.as_ptr()),
                access,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                None,
                OPEN_EXISTING,
                FILE_ATTRIBUTE_NORMAL,
                None,
            )
        } {
            Ok(handle) => return Ok(DeviceHandle(handle)),
            Err(error) => last_error = Some(error.to_string()),
        }
    }

    Err(BatteryReadError::Open(
        last_error.unwrap_or_else(|| path.to_owned()),
    ))
}

struct PreparsedData(PHIDP_PREPARSED_DATA);

impl PreparsedData {
    fn new(handle: HANDLE) -> Result<Self, BatteryReadError> {
        let mut preparsed = PHIDP_PREPARSED_DATA::default();
        // SAFETY: the handle is open and HID API owns the preparsed buffer.
        if unsafe { HidD_GetPreparsedData(handle, &mut preparsed) } == 0 {
            return Err(BatteryReadError::Preparsed);
        }
        Ok(Self(preparsed))
    }
}

impl Drop for PreparsedData {
    fn drop(&mut self) {
        // SAFETY: `self.0` came from a successful `HidD_GetPreparsedData`.
        unsafe {
            HidD_FreePreparsedData(self.0);
        }
    }
}

impl Drop for DeviceHandle {
    fn drop(&mut self) {
        // SAFETY: this guard owns an open HID handle and closes it once.
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

struct DeviceHandle(HANDLE);

fn capabilities(preparsed: PHIDP_PREPARSED_DATA) -> Result<HIDP_CAPS, BatteryReadError> {
    let mut caps = HIDP_CAPS::default();
    // SAFETY: `preparsed` is valid for the lifetime of its guard.
    if unsafe { HidP_GetCaps(preparsed, &mut caps) } != HIDP_STATUS_SUCCESS {
        return Err(BatteryReadError::Caps);
    }
    Ok(caps)
}

fn read_feature(
    handle: HANDLE,
    preparsed: PHIDP_PREPARSED_DATA,
    caps: &HIDP_CAPS,
) -> Result<Option<u8>, BatteryReadError> {
    let length = usize::from(caps.FeatureReportByteLength);
    if length == 0 {
        return Ok(None);
    }

    for value_cap in value_caps(preparsed, HidP_Feature) {
        if !is_battery_cap(&value_cap) {
            continue;
        }
        let mut report = vec![0u8; length];
        report[0] = value_cap.ReportID;
        let ok =
            unsafe { HidD_GetFeature(handle, report.as_mut_ptr().cast::<c_void>(), length as u32) };
        if ok == 0 {
            continue;
        }
        if let Some(level) = usage_value(preparsed, HidP_Feature, &value_cap, &report) {
            return Ok(Some(level));
        }
    }
    Ok(None)
}

fn read_input(
    path: &str,
    preparsed: PHIDP_PREPARSED_DATA,
    caps: &HIDP_CAPS,
) -> Result<Option<u8>, BatteryReadError> {
    let input_caps = value_caps(preparsed, HidP_Input);
    let battery_caps: Vec<&HIDP_VALUE_CAPS> = input_caps
        .iter()
        .filter(|cap| is_battery_cap(cap))
        .collect();
    if battery_caps.is_empty() {
        return Ok(None);
    }

    let length = usize::from(caps.InputReportByteLength);
    if length == 0 {
        return Ok(None);
    }

    let api = HidApi::new().map_err(|error| BatteryReadError::Open(error.to_string()))?;
    let c_path = CString::new(path).map_err(|_| BatteryReadError::Open(path.to_owned()))?;
    let device = api
        .open_path(c_path.as_c_str())
        .map_err(|error| BatteryReadError::Open(error.to_string()))?;

    let mut report = vec![0u8; length];
    let Ok(read) = device.read_timeout(&mut report, 150) else {
        return Ok(None);
    };
    if read == 0 {
        return Ok(None);
    }
    report.truncate(read);

    for value_cap in battery_caps {
        if let Some(level) = usage_value(preparsed, HidP_Input, value_cap, &report) {
            return Ok(Some(level));
        }
    }
    Ok(None)
}

fn value_caps(
    preparsed: PHIDP_PREPARSED_DATA,
    report_type: HIDP_REPORT_TYPE,
) -> Vec<HIDP_VALUE_CAPS> {
    let mut caps = vec![HIDP_VALUE_CAPS::default(); 128];
    let mut length = u16::try_from(caps.len()).unwrap_or(0);
    let status =
        unsafe { HidP_GetValueCaps(report_type, caps.as_mut_ptr(), &mut length, preparsed) };
    if status != HIDP_STATUS_SUCCESS {
        return Vec::new();
    }
    caps.truncate(usize::from(length));
    caps
}

fn is_battery_cap(cap: &HIDP_VALUE_CAPS) -> bool {
    BATTERY_USAGES
        .iter()
        .any(|(page, usage)| cap.UsagePage == *page && cap_has_usage(cap, *usage))
}

fn cap_has_usage(cap: &HIDP_VALUE_CAPS, usage: u16) -> bool {
    unsafe {
        if cap.IsRange != 0 {
            cap.Anonymous.Range.UsageMin <= usage && usage <= cap.Anonymous.Range.UsageMax
        } else {
            cap.Anonymous.NotRange.Usage == usage
        }
    }
}

fn usage_value(
    preparsed: PHIDP_PREPARSED_DATA,
    report_type: HIDP_REPORT_TYPE,
    cap: &HIDP_VALUE_CAPS,
    report: &[u8],
) -> Option<u8> {
    let usage = BATTERY_USAGES
        .iter()
        .find(|(page, usage)| cap.UsagePage == *page && cap_has_usage(cap, *usage))
        .map(|(_, usage)| *usage)?;
    let mut value = 0u32;
    let status = unsafe {
        HidP_GetUsageValue(
            report_type,
            cap.UsagePage,
            Some(cap.LinkCollection),
            usage,
            &mut value,
            preparsed,
            report,
        )
    };
    (status == HIDP_STATUS_SUCCESS).then(|| scale_percent(value, cap.LogicalMax))
}

fn scale_percent(value: u32, logical_max: i32) -> u8 {
    if value <= 100 {
        return u8::try_from(value).unwrap_or(100);
    }
    if logical_max > 100 {
        let scaled = u64::from(value) * 100 / u64::try_from(logical_max).unwrap_or(1);
        return u8::try_from(scaled.min(100)).unwrap_or(100);
    }
    100
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percentages_are_clamped_and_scaled() {
        assert_eq!(scale_percent(0, 100), 0);
        assert_eq!(scale_percent(95, 100), 95);
        assert_eq!(scale_percent(95, 255), 95);
        assert_eq!(scale_percent(255, 255), 100);
        assert_eq!(scale_percent(150, 255), 58);
        assert_eq!(scale_percent(300, 0), 100);
    }

    #[test]
    fn standard_battery_usage_priority_is_documented() {
        assert_eq!(BATTERY_USAGES[0], (0x0085, 0x0065));
        assert_eq!(BATTERY_USAGES[1], (0x0006, 0x0020));
    }

    #[test]
    #[ignore = "requires a HID device"]
    fn reads_a_real_standard_battery() {
        let api = HidApi::new().expect("hidapi");
        for info in api.device_list() {
            let path = info.path().to_string_lossy().into_owned();
            if path.is_empty() {
                continue;
            }
            match read_standard_battery(&path) {
                Ok(Some(level)) => println!("{}: {level}%", path),
                Ok(None) => {}
                Err(error) => println!("{}: {error}", path),
            }
        }
    }
}
