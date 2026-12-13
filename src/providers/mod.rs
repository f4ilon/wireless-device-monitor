//! Provider contract and endpoint snapshots.
//!
//! Providers own their transport details and never see logical `DeviceId`s:
//! they emit [`EndpointKey`]s and snapshots that the core correlates with
//! devices through the identity resolver.

use std::sync::mpsc::{Receiver, Sender};

use crate::core::{
    battery::{BatteryReading, BatterySlot},
    connection::ConnectionState,
    device::{DeviceCategory, ProviderId, Transport},
    identity::{EndpointKey, HardwareKey},
};

pub mod ble;
pub mod hid;
pub mod manufacturers;
pub mod windows;

/// What a provider can do without blocking the UI thread.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Capabilities {
    /// The provider pushes connection and battery changes on its own.
    pub push_events: bool,
    /// The provider supports idempotent status queries.
    pub safe_query: bool,
    /// The provider reads the standard GATT Battery Service.
    pub battery_service: bool,
}

/// One endpoint as currently seen by a provider.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EndpointSnapshot {
    pub key: EndpointKey,
    pub name: String,
    pub vendor: Option<String>,
    pub model: Option<String>,
    pub category: DeviceCategory,
    pub transport: Transport,
    pub connection: ConnectionState,
    pub hardware_keys: Vec<HardwareKey>,
    pub receiver_slot: Option<u8>,
    /// Receiving endpoint when this device is reachable through a dongle.
    pub parent_receiver: Option<EndpointKey>,
}

impl EndpointSnapshot {
    #[must_use]
    pub fn new(
        key: EndpointKey,
        name: impl Into<String>,
        category: DeviceCategory,
        transport: Transport,
    ) -> Self {
        Self {
            key,
            name: name.into(),
            vendor: None,
            model: None,
            category,
            transport,
            connection: ConnectionState::Unknown,
            hardware_keys: Vec::new(),
            receiver_slot: None,
            parent_receiver: None,
        }
    }

    /// Adds persistent hardware keys, skipping duplicates.
    pub fn add_keys(&mut self, keys: impl IntoIterator<Item = HardwareKey>) {
        for key in keys {
            if !self.hardware_keys.contains(&key) {
                self.hardware_keys.push(key);
            }
        }
    }
}

/// Commands accepted by a provider worker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProviderCommand {
    /// Re-enumerate all endpoints of this provider.
    Enumerate,
    /// Re-read one endpoint (battery status only).
    Refresh(EndpointKey),
    /// The OS is suspending; pause polling and background scans.
    Suspend,
    /// The OS resumed from sleep; restart timers and re-enumerate.
    SystemResume,
    /// Stop the worker and release handles.
    Shutdown,
}

/// Events published by a provider worker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProviderEvent {
    EndpointsDiscovered {
        provider: ProviderId,
        snapshots: Vec<EndpointSnapshot>,
    },
    EndpointUpdated(EndpointSnapshot),
    EndpointRemoved(EndpointKey),
    BatteryUpdated {
        endpoint: EndpointKey,
        slot: BatterySlot,
        reading: BatteryReading,
    },
    ProviderDiagnostic {
        provider: ProviderId,
        error: ProviderError,
    },
}

/// A non-fatal provider failure shown in diagnostics.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderError {
    pub message: String,
}

impl ProviderError {
    #[must_use]
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

/// Blocking or async provider worker running outside the UI thread.
pub trait ProviderWorker: Send + 'static {
    fn id(&self) -> ProviderId;

    fn capabilities(&self) -> Capabilities;

    /// Runs the provider until [`ProviderCommand::Shutdown`] or a closed channel.
    fn run(self: Box<Self>, commands: Receiver<ProviderCommand>, events: Sender<ProviderEvent>);
}
