//! Vendor `SafeQuery` protocols.
//!
//! Every protocol is registered here with an explicit `VID:PID` (and vendor
//! collection) match. This registry *is* the SafeQuery whitelist: nothing
//! outside it is queried, and only idempotent battery/status reads exist.

use std::ffi::CString;

use hidapi::{HidApi, HidDevice};
use thiserror::Error;

use crate::core::device::DeviceCategory;

pub mod alienware;
pub mod am_infinity;
pub mod asus;
pub mod atk;
pub mod compx;
pub mod hyperx;
pub mod jbl;
pub mod keychron;
pub mod logitech;
pub mod mchose;
pub mod nzxt;
pub mod razer;
pub mod sinowealth;
pub mod steelseries;
pub mod urx;
pub mod vaxee;

/// Failure while opening a vendor HID collection or parsing its reply.
#[derive(Debug, Error)]
pub enum VendorError {
    #[error("HID error: {0}")]
    Hid(#[from] hidapi::HidError),
    #[error("protocol error: {0}")]
    Protocol(String),
}

pub type VendorResult<T> = std::result::Result<T, VendorError>;

/// Opens a vendor collection read/write. No output apart from protocol
/// battery/status queries is ever sent.
pub fn open(api: &HidApi, path: &str) -> VendorResult<HidDevice> {
    let path =
        CString::new(path).map_err(|_| VendorError::Protocol("HID path contains NUL".into()))?;
    Ok(api.open_path(path.as_c_str())?)
}

/// One battery reading returned by a vendor protocol.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VendorReading {
    pub percent: u8,
    pub charging: Option<bool>,
}

impl VendorReading {
    #[must_use]
    pub fn new(percent: u8, charging: Option<bool>) -> Option<Self> {
        (percent <= 100).then_some(Self { percent, charging })
    }
}

/// One logical device reachable through a vendor HID collection.
///
/// A receiver collection can expose several devices, each in its own slot;
/// `slot` is `None` when the collection belongs to a single device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VendorDevice {
    pub slot: Option<u8>,
    pub name: Option<String>,
    pub category: Option<DeviceCategory>,
    pub reading: VendorReading,
}

impl VendorDevice {
    #[must_use]
    pub fn new(reading: VendorReading) -> Self {
        Self {
            slot: None,
            name: None,
            category: None,
            reading,
        }
    }

    #[must_use]
    pub fn in_slot(slot: u8, reading: VendorReading) -> Self {
        Self {
            slot: Some(slot),
            ..Self::new(reading)
        }
    }

    #[must_use]
    pub fn named(mut self, name: &str) -> Self {
        let name = name.trim();
        if !name.is_empty() {
            self.name = Some(name.to_owned());
        }
        self
    }

    #[must_use]
    pub fn categorized(mut self, category: DeviceCategory) -> Self {
        self.category = Some(category);
        self
    }
}

/// HID collection passed to a vendor protocol.
#[derive(Debug, Clone, Copy)]
pub struct DeviceView<'a> {
    pub path: &'a str,
    pub vendor_id: u16,
    pub product_id: u16,
    pub usage_page: u16,
    pub usage: u16,
}

impl DeviceView<'_> {
    #[must_use]
    pub fn is(&self, vendor_id: u16, product_id: u16) -> bool {
        self.vendor_id == vendor_id && self.product_id == product_id
    }

    #[must_use]
    pub fn is_vendor(&self, vendor_id: u16) -> bool {
        self.vendor_id == vendor_id
    }

    #[must_use]
    pub fn is_usage(&self, usage_page: u16, usage: u16) -> bool {
        self.usage_page == usage_page && self.usage == usage
    }
}

/// A read-only vendor battery protocol.
pub trait VendorProtocol: Send + Sync {
    fn name(&self) -> &'static str;

    /// Exact `VID:PID`/collection match.
    fn matches(&self, device: &DeviceView<'_>) -> bool;

    /// Reads battery levels of every logical device behind this collection.
    ///
    /// An empty vector means the device did not answer.
    ///
    /// # Errors
    ///
    /// Returns an error for I/O failures or malformed responses so the caller
    /// can back off without hiding the device.
    fn read(&self, api: &HidApi, device: &DeviceView<'_>) -> VendorResult<Vec<VendorDevice>>;
}

static PROTOCOLS: &[&dyn VendorProtocol] = &[
    &compx::Compx,
    &sinowealth::Sinowealth,
    &logitech::Logitech,
    &razer::Razer,
    &steelseries::SteelSeries,
    &asus::Asus,
    &hyperx::HyperX,
    &vaxee::Vaxee,
    &keychron::Keychron,
    &atk::AtkKeyboard,
    &nzxt::Nzxt,
    &alienware::Alienware,
    &mchose::MchoseG7,
    &urx::Urx,
    &am_infinity::AmInfinity,
    &jbl::Jbl,
];

/// Finds the first matching protocol.
#[must_use]
pub fn find(device: &DeviceView<'_>) -> Option<&'static dyn VendorProtocol> {
    PROTOCOLS
        .iter()
        .copied()
        .find(|protocol| protocol.matches(device))
}
