//! Discovery coordinator: merges provider snapshots into logical devices.

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, Sender},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant, SystemTime},
};

use thiserror::Error;
use tracing::{debug, info, warn};

use crate::{
    core::{
        battery::{BatteryReading, BatterySlot, BatteryState, STALE_TTL},
        connection::ConnectionState,
        device::{Device, DeviceCategory, DeviceId, Transport},
        identity::{DeviceProfile, EndpointKey},
    },
    platform::system_events::{SystemEvent, SystemEventMonitor},
    providers::{EndpointSnapshot, ProviderEvent, ProviderWorker},
    storage::{Storage, StorageCommand, StorageError, repository},
};

const TICK_INTERVAL: Duration = Duration::from_millis(100);
const STALE_AFTER_MS: i64 = STALE_TTL.as_millis() as i64;
const FRESHNESS_CHECK_INTERVAL: Duration = Duration::from_secs(30);
const DISCONNECT_DEBOUNCE: Duration = Duration::from_secs(2);

/// Errors produced while starting discovery.
#[derive(Debug, Error)]
pub enum DiscoveryError {
    #[error("storage error: {0}")]
    Storage(#[from] StorageError),
    #[error("failed to start discovery thread: {0}")]
    Thread(#[from] std::io::Error),
}

/// UI requests applied by the discovery thread, which owns storage access.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UiCommand {
    Rename {
        device_id: DeviceId,
        name: Option<String>,
    },
    SetHidden {
        device_id: DeviceId,
        hidden: bool,
    },
    Merge {
        from: DeviceId,
        into: DeviceId,
    },
    Unmerge {
        alias_id: i64,
    },
    RequestAliases {
        device_id: DeviceId,
    },
    SetThreshold {
        device_id: DeviceId,
        threshold: Option<u8>,
    },
    SetFavorite {
        device_id: DeviceId,
        favorite: bool,
    },
    RequestNotificationStates,
    PutNotificationState(crate::storage::repository::NotificationStateRow),
}

/// One persistent hardware alias shown in the unmerge dialog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AliasInfo {
    pub id: i64,
    pub key_type: String,
    pub key_value: String,
    pub transport: crate::core::device::Transport,
    pub is_manual_override: bool,
}

/// Reply to [`UiCommand::RequestAliases`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AliasResponse {
    pub device_id: DeviceId,
    pub aliases: Vec<AliasInfo>,
}

/// Receiver for immutable device snapshots consumed by the UI.
pub struct DiscoveryHandle {
    snapshots: Receiver<Arc<Vec<Device>>>,
    aliases: Receiver<AliasResponse>,
    notification_states: Receiver<Vec<crate::storage::repository::NotificationStateRow>>,
    commands: Sender<UiCommand>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl DiscoveryHandle {
    /// Returns the latest published snapshot if the UI is behind.
    #[must_use]
    pub fn try_recv(&self) -> Option<Arc<Vec<Device>>> {
        self.snapshots.try_recv().ok()
    }

    /// Returns an alias list if one arrived since the last call.
    #[must_use]
    pub fn try_recv_aliases(&self) -> Option<AliasResponse> {
        self.aliases.try_recv().ok()
    }

    /// Returns persisted notification states if a reply arrived.
    #[must_use]
    pub fn try_recv_notification_states(
        &self,
    ) -> Option<Vec<crate::storage::repository::NotificationStateRow>> {
        self.notification_states.try_recv().ok()
    }

    /// Renames a device; an empty name restores the system name.
    ///
    /// # Errors
    ///
    /// Returns an error when the discovery thread has stopped.
    pub fn rename(
        &self,
        device_id: &DeviceId,
        name: Option<&str>,
    ) -> Result<(), std::sync::mpsc::SendError<UiCommand>> {
        self.commands.send(UiCommand::Rename {
            device_id: device_id.clone(),
            name: name
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(str::to_owned),
        })
    }

    /// Hides or shows a device in the list.
    ///
    /// # Errors
    ///
    /// Returns an error when the discovery thread has stopped.
    pub fn set_hidden(
        &self,
        device_id: &DeviceId,
        hidden: bool,
    ) -> Result<(), std::sync::mpsc::SendError<UiCommand>> {
        self.commands.send(UiCommand::SetHidden {
            device_id: device_id.clone(),
            hidden,
        })
    }

    /// Merges `from` into `into`.
    ///
    /// # Errors
    ///
    /// Returns an error when the discovery thread has stopped.
    pub fn merge(
        &self,
        from: &DeviceId,
        into: &DeviceId,
    ) -> Result<(), std::sync::mpsc::SendError<UiCommand>> {
        self.commands.send(UiCommand::Merge {
            from: from.clone(),
            into: into.clone(),
        })
    }

    /// Splits one hardware alias into a new device.
    ///
    /// # Errors
    ///
    /// Returns an error when the discovery thread has stopped.
    pub fn unmerge(&self, alias_id: i64) -> Result<(), std::sync::mpsc::SendError<UiCommand>> {
        self.commands.send(UiCommand::Unmerge { alias_id })
    }

    /// Asks the discovery thread for the aliases of a device.
    ///
    /// # Errors
    ///
    /// Returns an error when the discovery thread has stopped.
    pub fn request_aliases(
        &self,
        device_id: &DeviceId,
    ) -> Result<(), std::sync::mpsc::SendError<UiCommand>> {
        self.commands.send(UiCommand::RequestAliases {
            device_id: device_id.clone(),
        })
    }

    /// Stores a per-device low-battery threshold override.
    ///
    /// # Errors
    ///
    /// Returns an error when the discovery thread has stopped.
    pub fn set_threshold(
        &self,
        device_id: &DeviceId,
        threshold: Option<u8>,
    ) -> Result<(), std::sync::mpsc::SendError<UiCommand>> {
        self.commands.send(UiCommand::SetThreshold {
            device_id: device_id.clone(),
            threshold,
        })
    }

    /// Marks or unmarks a device as pinned to the tray.
    ///
    /// # Errors
    ///
    /// Returns an error when the discovery thread has stopped.
    pub fn set_favorite(
        &self,
        device_id: &DeviceId,
        favorite: bool,
    ) -> Result<(), std::sync::mpsc::SendError<UiCommand>> {
        self.commands.send(UiCommand::SetFavorite {
            device_id: device_id.clone(),
            favorite,
        })
    }

    /// Asks for the persisted notification hysteresis states.
    ///
    /// # Errors
    ///
    /// Returns an error when the discovery thread has stopped.
    pub fn request_notification_states(&self) -> Result<(), std::sync::mpsc::SendError<UiCommand>> {
        self.commands.send(UiCommand::RequestNotificationStates)
    }

    /// Persists one notification hysteresis state.
    ///
    /// # Errors
    ///
    /// Returns an error when the discovery thread has stopped.
    pub fn put_notification_state(
        &self,
        state: crate::storage::repository::NotificationStateRow,
    ) -> Result<(), std::sync::mpsc::SendError<UiCommand>> {
        self.commands.send(UiCommand::PutNotificationState(state))
    }
}

impl Drop for DiscoveryHandle {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Starts PnP and HID discovery in a background thread.
///
/// # Errors
///
/// Returns an error when the database cannot be read or the thread cannot start.
pub fn spawn(
    storage: Storage,
    initial: Vec<Device>,
    poll_interval: Duration,
) -> Result<DiscoveryHandle, DiscoveryError> {
    let (monitor, control) = SystemEventMonitor::subscribe();
    spawn_with_options(
        storage,
        initial,
        poll_interval,
        vec![
            Box::new(crate::providers::windows::WindowsPnpProvider),
            Box::new(crate::providers::hid::HidProvider),
            Box::new(crate::providers::ble::BleProvider::new(poll_interval)),
        ],
        DISCONNECT_DEBOUNCE,
        Some(monitor),
        control,
    )
}

/// Starts discovery with an explicit provider list (used by tests).
///
/// # Errors
///
/// Returns an error when the thread cannot start.
pub fn spawn_with_providers(
    storage: Storage,
    initial: Vec<Device>,
    poll_interval: Duration,
    providers: Vec<Box<dyn ProviderWorker>>,
) -> Result<DiscoveryHandle, DiscoveryError> {
    spawn_with_options(
        storage,
        initial,
        poll_interval,
        providers,
        DISCONNECT_DEBOUNCE,
        None,
        mpsc::channel().1,
    )
}

fn spawn_with_options(
    storage: Storage,
    initial: Vec<Device>,
    poll_interval: Duration,
    providers: Vec<Box<dyn ProviderWorker>>,
    disconnect_debounce: Duration,
    monitor: Option<SystemEventMonitor>,
    control: Receiver<SystemEvent>,
) -> Result<DiscoveryHandle, DiscoveryError> {
    let (publisher, snapshots) = mpsc::channel();
    let (command_tx, command_rx) = mpsc::channel();
    let (alias_tx, alias_rx) = mpsc::channel();
    let (notify_tx, notify_rx) = mpsc::channel();
    let stop = Arc::new(AtomicBool::new(false));
    let stop_thread = Arc::clone(&stop);

    let thread = thread::Builder::new()
        .name("wdm-discovery".to_owned())
        .spawn(move || {
            let mut service = DiscoveryService::new(
                storage,
                initial,
                poll_interval,
                providers,
                publisher,
                disconnect_debounce,
                monitor,
                control,
                command_rx,
                alias_tx,
                notify_tx,
            );
            service.run(&stop_thread);
        })?;

    Ok(DiscoveryHandle {
        snapshots,
        aliases: alias_rx,
        notification_states: notify_rx,
        commands: command_tx,
        stop,
        thread: Some(thread),
    })
}

struct DiscoveryService {
    manager: crate::core::provider_manager::ProviderManager,
    storage: Storage,
    devices: HashMap<DeviceId, Device>,
    endpoints: HashMap<EndpointKey, DeviceId>,
    endpoint_states: HashMap<EndpointKey, ConnectionState>,
    endpoint_parents: HashMap<EndpointKey, EndpointKey>,
    pending_removals: HashMap<EndpointKey, Instant>,
    disconnect_debounce: Duration,
    control: Receiver<SystemEvent>,
    commands: Receiver<UiCommand>,
    alias_tx: Sender<AliasResponse>,
    notify_tx: Sender<Vec<crate::storage::repository::NotificationStateRow>>,
    _monitor: Option<SystemEventMonitor>,
    suspended: bool,
    stabilize_until: Instant,
    enumerate_at: Option<Instant>,
    publisher: Sender<Arc<Vec<Device>>>,
    dirty: bool,
    reconcile_at: Instant,
    reconciled: bool,
    next_freshness_check: Instant,
}

impl DiscoveryService {
    #[allow(clippy::too_many_arguments)]
    fn new(
        storage: Storage,
        initial: Vec<Device>,
        poll_interval: Duration,
        providers: Vec<Box<dyn ProviderWorker>>,
        publisher: Sender<Arc<Vec<Device>>>,
        disconnect_debounce: Duration,
        monitor: Option<SystemEventMonitor>,
        control: Receiver<SystemEvent>,
        commands: Receiver<UiCommand>,
        alias_tx: Sender<AliasResponse>,
        notify_tx: Sender<Vec<crate::storage::repository::NotificationStateRow>>,
    ) -> Self {
        let mut manager = crate::core::provider_manager::ProviderManager::new(poll_interval);
        for provider in providers {
            let name = provider.id();
            if let Err(error) = manager.register(provider) {
                warn!(provider = %name, %error, "failed to start discovery provider");
            }
        }
        manager.enumerate();

        let devices = initial
            .into_iter()
            .map(|device| (device.id.clone(), device))
            .collect();

        Self {
            manager,
            storage,
            devices,
            endpoints: HashMap::new(),
            endpoint_states: HashMap::new(),
            endpoint_parents: HashMap::new(),
            pending_removals: HashMap::new(),
            disconnect_debounce,
            control,
            commands,
            alias_tx,
            notify_tx,
            _monitor: monitor,
            suspended: false,
            stabilize_until: Instant::now(),
            enumerate_at: None,
            publisher,
            dirty: false,
            reconcile_at: Instant::now() + Duration::from_secs(5),
            reconciled: false,
            next_freshness_check: Instant::now() + FRESHNESS_CHECK_INTERVAL,
        }
    }

    fn run(&mut self, stop: &AtomicBool) {
        if !self.publish() {
            return;
        }

        while !stop.load(Ordering::Relaxed) {
            while let Ok(event) = self.control.try_recv() {
                self.handle_system_event(event);
            }
            while let Ok(command) = self.commands.try_recv() {
                self.apply_ui_command(command);
            }
            if let Some(at) = self.enumerate_at
                && Instant::now() >= at
            {
                self.manager.enumerate();
                self.enumerate_at = None;
            }

            let events = self.manager.tick();
            for event in events {
                self.handle_event(event);
            }
            let now = Instant::now();
            if !self.suspended {
                self.flush_removals(now);
                if !self.reconciled && now >= self.reconcile_at {
                    self.reconcile_missing();
                    self.reconciled = true;
                }
                if now >= self.next_freshness_check {
                    self.mark_expired_batteries();
                    self.next_freshness_check = now + FRESHNESS_CHECK_INTERVAL;
                }
            }
            if self.dirty && !self.publish() {
                break;
            }
            thread::sleep(TICK_INTERVAL);
        }
    }

    fn handle_system_event(&mut self, event: SystemEvent) {
        match event {
            SystemEvent::Suspended => {
                if !self.suspended {
                    self.suspended = true;
                    self.manager.suspend();
                    info!("system suspend: polling paused");
                }
            }
            SystemEvent::Resumed => {
                self.suspended = false;
                self.manager.resume();
                let now = Instant::now();
                self.stabilize_until = now + Duration::from_secs(5);
                self.reconcile_at = now + Duration::from_secs(5);
                self.reconciled = false;
                info!("system resume: five-second stabilization window started");
            }
            SystemEvent::DevicesChanged => {
                if !self.suspended {
                    self.enumerate_at = Some(Instant::now() + Duration::from_millis(300));
                }
            }
        }
    }

    fn publish(&mut self) -> bool {
        let mut devices: Vec<Device> = self.devices.values().cloned().collect();
        devices.sort_by(|left, right| {
            left.display_name()
                .to_lowercase()
                .cmp(&right.display_name().to_lowercase())
        });
        self.dirty = false;
        self.publisher.send(Arc::new(devices)).is_ok()
    }

    fn handle_event(&mut self, event: ProviderEvent) {
        match event {
            ProviderEvent::EndpointsDiscovered {
                provider,
                snapshots,
            } => {
                let seen: HashSet<EndpointKey> = snapshots
                    .iter()
                    .map(|snapshot| snapshot.key.clone())
                    .collect();
                let stale: Vec<EndpointKey> = self
                    .endpoints
                    .keys()
                    .filter(|endpoint| endpoint.provider == provider && !seen.contains(*endpoint))
                    .cloned()
                    .collect();
                for endpoint in stale {
                    self.schedule_removal(&endpoint);
                }
                for snapshot in snapshots {
                    self.apply_snapshot(snapshot);
                }
            }
            ProviderEvent::EndpointUpdated(snapshot) => self.apply_snapshot(snapshot),
            ProviderEvent::EndpointRemoved(endpoint) => self.schedule_removal(&endpoint),
            ProviderEvent::BatteryUpdated {
                endpoint,
                slot,
                reading,
            } => self.apply_battery(&endpoint, slot, reading),
            ProviderEvent::ProviderDiagnostic { .. } => {}
        }
    }

    fn apply_snapshot(&mut self, snapshot: EndpointSnapshot) {
        if snapshot.hardware_keys.is_empty() {
            debug!(endpoint = %snapshot.key.native_id, "skipping endpoint without hardware keys");
            return;
        }

        let Some(writer) = self.storage.handle() else {
            warn!("storage is read-only; discovery cannot persist devices");
            return;
        };

        let provider = snapshot.key.provider.clone();
        let profile = DeviceProfile {
            canonical_name: snapshot.name.clone(),
            vendor: snapshot.vendor.clone(),
            model: snapshot.model.clone(),
            category: snapshot.category,
            transport: snapshot.transport,
            provider: provider.clone(),
        };

        let device_id = match writer.resolve_identity(&profile, &snapshot.hardware_keys) {
            Ok(device_id) => device_id,
            Err(error) => {
                warn!(%error, endpoint = %snapshot.key.native_id, "identity resolution failed");
                return;
            }
        };
        self.endpoints
            .insert(snapshot.key.clone(), device_id.clone());
        self.endpoint_states
            .insert(snapshot.key.clone(), snapshot.connection);
        self.pending_removals.remove(&snapshot.key);
        if let Some(parent) = snapshot.parent_receiver.clone() {
            self.endpoint_parents.insert(snapshot.key.clone(), parent);
        }

        let now = SystemTime::now();
        let connection = self.connection_for(&device_id);
        let mut metadata_changed = false;
        let metadata = {
            let device = self
                .devices
                .entry(device_id.clone())
                .or_insert_with(|| Device {
                    id: device_id.clone(),
                    name: snapshot.name.clone(),
                    custom_name: None,
                    is_hidden: false,
                    is_favorite: false,
                    low_battery_threshold: None,
                    vendor: snapshot.vendor.clone(),
                    model: snapshot.model.clone(),
                    category: snapshot.category,
                    active_transport: snapshot.transport,
                    known_transports: transport_list(snapshot.transport),
                    parent_receiver: None,
                    connection,
                    battery: BatteryState::Unknown,
                    last_seen: now,
                    sources: vec![provider.clone()],
                });

            if name_score(&snapshot.name) > name_score(&device.name) {
                device.name.clone_from(&snapshot.name);
                metadata_changed = true;
            }
            if device.vendor.is_none() && snapshot.vendor.is_some() {
                device.vendor.clone_from(&snapshot.vendor);
                metadata_changed = true;
            }
            if device.model.is_none() && snapshot.model.is_some() {
                device.model.clone_from(&snapshot.model);
                metadata_changed = true;
            }
            if device.category == DeviceCategory::Other
                && snapshot.category != DeviceCategory::Other
            {
                device.category = snapshot.category;
                metadata_changed = true;
            }
            if snapshot.category == DeviceCategory::Receiver
                && device.category != DeviceCategory::Receiver
            {
                device.category = DeviceCategory::Receiver;
                metadata_changed = true;
            }
            if snapshot.transport != Transport::Unknown
                && (device.active_transport == Transport::Unknown
                    || (snapshot.connection.is_active() && snapshot.transport == Transport::UsbHid))
                && device.active_transport != snapshot.transport
            {
                device.active_transport = snapshot.transport;
                metadata_changed = true;
            }
            if snapshot.transport != Transport::Unknown
                && !device.known_transports.contains(&snapshot.transport)
            {
                device.known_transports.push(snapshot.transport);
            }

            device.connection = connection;
            device.last_seen = now;
            if connection != ConnectionState::Connected {
                device.battery.mark_stale();
            }
            if !device.sources.contains(&provider) {
                device.sources.push(provider.clone());
            }

            (
                device.name.clone(),
                device.vendor.clone(),
                device.model.clone(),
                device.category,
                device.active_transport,
            )
        };

        if metadata_changed {
            let (name, vendor, model, category, transport) = metadata;
            let _ = writer.update_device_metadata(
                &device_id,
                &name,
                vendor.as_deref(),
                model.as_deref(),
                category,
                transport,
            );
        }
        let _ = writer.send(StorageCommand::TouchDevice {
            device_id,
            state: connection,
            now: repository::unix_millis(now),
        });
        self.link_receiver_parents(&snapshot.key);
        self.dirty = true;
    }

    /// Links receiver children and their dongle once both endpoints are known,
    /// in whichever order the provider reports them.
    fn link_receiver_parents(&mut self, endpoint: &EndpointKey) {
        let related: Vec<(EndpointKey, EndpointKey)> = self
            .endpoint_parents
            .iter()
            .filter(|(child, parent)| *child == endpoint || *parent == endpoint)
            .map(|(child, parent)| (child.clone(), parent.clone()))
            .collect();
        for (child, parent) in related {
            self.link_receiver_parent(&child, &parent);
        }
    }

    fn link_receiver_parent(&mut self, child: &EndpointKey, parent: &EndpointKey) {
        let (Some(child_id), Some(parent_id)) = (
            self.endpoints.get(child).cloned(),
            self.endpoints.get(parent).cloned(),
        ) else {
            return;
        };
        if child_id == parent_id {
            return;
        }
        let Some(device) = self.devices.get_mut(&child_id) else {
            return;
        };
        if device.parent_receiver.as_ref() == Some(&parent_id) {
            return;
        }
        device.parent_receiver = Some(parent_id.clone());
        self.dirty = true;
        if let Some(writer) = self.storage.handle() {
            let _ = writer.set_parent_receiver(&child_id, Some(&parent_id));
        }
    }

    fn apply_battery(
        &mut self,
        endpoint: &EndpointKey,
        slot: BatterySlot,
        reading: BatteryReading,
    ) {
        let Some(device_id) = self.endpoints.get(endpoint).cloned() else {
            debug!(endpoint = %endpoint.native_id, "battery from unknown endpoint");
            return;
        };
        self.endpoint_states
            .insert(endpoint.clone(), ConnectionState::Connected);
        let connection = self.connection_for(&device_id);
        let Some(device) = self.devices.get_mut(&device_id) else {
            return;
        };

        let now = SystemTime::now();
        let mut slots = match &device.battery {
            BatteryState::Known { slots, .. } => slots.clone(),
            BatteryState::Unsupported | BatteryState::Unknown => BTreeMap::new(),
        };
        let replaced = match slots.get(&slot) {
            Some(existing) => reading.supersedes(existing, now),
            None => true,
        };
        if !replaced {
            debug!(
                endpoint = %endpoint.native_id,
                slot = slot.as_str(),
                "kept the preferred battery source"
            );
            return;
        }

        slots.insert(slot, reading.clone());
        let primary = slots
            .get(&BatterySlot::Main)
            .or_else(|| slots.values().min_by_key(|reading| reading.percent()))
            .cloned()
            .unwrap_or_else(|| reading.clone());
        device.battery = BatteryState::Known {
            primary,
            slots,
            is_stale: false,
        };
        device.battery.mark_expired(now);
        device.last_seen = now;
        device.connection = connection;
        self.dirty = true;

        if let Some(writer) = self.storage.handle() {
            let row = repository::BatteryRow {
                device_id: device_id.clone(),
                slot,
                percent: reading.percent(),
                charging: reading.charging(),
                confidence: reading.confidence(),
                source: reading.source().clone(),
                observed_at: repository::unix_millis(reading.observed_at()),
            };
            let _ = writer.record_battery(row);
            let _ = writer.send(StorageCommand::TouchDevice {
                device_id,
                state: connection,
                now: repository::unix_millis(now),
            });
        }
    }

    fn remove_endpoint(&mut self, endpoint: &EndpointKey) {
        let Some(device_id) = self.endpoints.remove(endpoint) else {
            return;
        };
        self.endpoint_states.remove(endpoint);
        self.pending_removals.remove(endpoint);
        self.endpoint_parents.remove(endpoint);

        let connection = self.connection_for(&device_id);
        let state = if connection == ConnectionState::Unknown {
            ConnectionState::Disconnected
        } else {
            connection
        };
        let Some(device) = self.devices.get_mut(&device_id) else {
            return;
        };

        device.connection = state;
        device.last_seen = SystemTime::now();
        if state != ConnectionState::Connected {
            device.battery.mark_stale();
        }
        self.dirty = true;

        if let Some(writer) = self.storage.handle() {
            let _ = writer.send(StorageCommand::TouchDevice {
                device_id,
                state,
                now: repository::unix_millis(device.last_seen),
            });
        }
    }

    /// Defers a disconnect so a transient provider gap does not flicker the UI.
    fn schedule_removal(&mut self, endpoint: &EndpointKey) {
        if !self.endpoints.contains_key(endpoint) {
            return;
        }
        let deadline = Instant::now() + self.disconnect_debounce;
        self.pending_removals
            .entry(endpoint.clone())
            .or_insert(deadline);
    }

    fn flush_removals(&mut self, now: Instant) {
        if now < self.stabilize_until {
            return;
        }
        let expired: Vec<EndpointKey> = self
            .pending_removals
            .iter()
            .filter(|(_, deadline)| **deadline <= now)
            .map(|(endpoint, _)| endpoint.clone())
            .collect();
        for endpoint in expired {
            self.pending_removals.remove(&endpoint);
            self.remove_endpoint(&endpoint);
        }
    }

    fn connection_for(&self, device_id: &DeviceId) -> ConnectionState {
        self.endpoints
            .iter()
            .filter(|(_, mapped)| *mapped == device_id)
            .filter_map(|(endpoint, _)| self.endpoint_states.get(endpoint).copied())
            .fold(ConnectionState::Unknown, ConnectionState::merge)
    }

    /// Ages cached battery readings so the UI can show them as stale.
    fn mark_expired_batteries(&mut self) {
        let now = SystemTime::now();
        let mut changed = false;
        for device in self.devices.values_mut() {
            if device.battery.mark_expired(now) {
                changed = true;
            }
        }
        if changed {
            self.dirty = true;
        }
    }

    fn apply_ui_command(&mut self, command: UiCommand) {
        match command {
            UiCommand::Rename { device_id, name } => {
                let Some(device) = self.devices.get_mut(&device_id) else {
                    return;
                };
                if device.custom_name == name {
                    return;
                }
                device.custom_name = name.clone();
                self.dirty = true;
                if let Some(writer) = self.storage.handle() {
                    let _ = writer.set_custom_name(&device_id, name.as_deref());
                }
            }
            UiCommand::SetHidden { device_id, hidden } => {
                let Some(device) = self.devices.get_mut(&device_id) else {
                    return;
                };
                if device.is_hidden == hidden {
                    return;
                }
                device.is_hidden = hidden;
                self.dirty = true;
                if let Some(writer) = self.storage.handle() {
                    let _ = writer.set_hidden(&device_id, hidden);
                }
            }
            UiCommand::Merge { from, into } => {
                if from == into {
                    return;
                }
                let merged = self
                    .storage
                    .handle()
                    .is_some_and(|writer| writer.merge_devices(&from, &into).is_ok());
                if !merged {
                    return;
                }
                for mapped in self.endpoints.values_mut() {
                    if *mapped == from {
                        *mapped = into.clone();
                    }
                }
                self.reload_devices();
            }
            UiCommand::Unmerge { alias_id } => {
                let unmerged = self
                    .storage
                    .handle()
                    .and_then(|writer| writer.unmerge_alias(alias_id).ok())
                    .flatten();
                if unmerged.is_some() {
                    self.reload_devices();
                    self.manager.enumerate();
                }
            }
            UiCommand::RequestAliases { device_id } => {
                let aliases = self
                    .storage
                    .aliases(&device_id)
                    .unwrap_or_default()
                    .into_iter()
                    .map(|row| AliasInfo {
                        id: row.id,
                        key_type: row.key_type,
                        key_value: row.key_value,
                        transport: row.transport,
                        is_manual_override: row.is_manual_override,
                    })
                    .collect();
                let _ = self.alias_tx.send(AliasResponse { device_id, aliases });
            }
            UiCommand::SetThreshold {
                device_id,
                threshold,
            } => {
                let Some(device) = self.devices.get_mut(&device_id) else {
                    return;
                };
                device.low_battery_threshold = threshold;
                self.dirty = true;
                if let Some(writer) = self.storage.handle() {
                    let _ = writer.set_low_battery_threshold(&device_id, threshold);
                }
            }
            UiCommand::SetFavorite {
                device_id,
                favorite,
            } => {
                let Some(device) = self.devices.get_mut(&device_id) else {
                    return;
                };
                device.is_favorite = favorite;
                self.dirty = true;
                if let Some(writer) = self.storage.handle() {
                    let _ = writer.set_favorite(&device_id, favorite);
                }
            }
            UiCommand::RequestNotificationStates => {
                let states = self.storage.notification_states().unwrap_or_default();
                let _ = self.notify_tx.send(states);
            }
            UiCommand::PutNotificationState(row) => {
                if let Some(writer) = self.storage.handle() {
                    let _ = writer.put_notification_state(&row);
                }
            }
        }
    }

    fn reload_devices(&mut self) {
        match load_initial_devices(&self.storage) {
            Ok(devices) => {
                self.devices = devices
                    .into_iter()
                    .map(|device| (device.id.clone(), device))
                    .collect();
            }
            Err(error) => warn!(%error, "failed to reload devices after merge"),
        }
        self.dirty = true;
    }

    /// Marks persisted devices that no provider has reported as disconnected.
    fn reconcile_missing(&mut self) {
        let missing: Vec<DeviceId> = self
            .devices
            .keys()
            .filter(|device_id| !self.endpoints.values().any(|mapped| mapped == *device_id))
            .cloned()
            .collect();
        if missing.is_empty() {
            return;
        }

        let now = SystemTime::now();
        for device_id in missing {
            let Some(device) = self.devices.get_mut(&device_id) else {
                continue;
            };
            device.connection = ConnectionState::Disconnected;
            device.last_seen = now;
            device.battery.mark_stale();
            if let Some(writer) = self.storage.handle() {
                let _ = writer.send(StorageCommand::TouchDevice {
                    device_id,
                    state: ConnectionState::Disconnected,
                    now: repository::unix_millis(now),
                });
            }
        }
        self.dirty = true;
    }
}

fn transport_list(transport: Transport) -> Vec<Transport> {
    if transport == Transport::Unknown {
        Vec::new()
    } else {
        vec![transport]
    }
}

fn name_score(name: &str) -> i32 {
    let name = name.to_lowercase();
    let mut score = i32::try_from(name.len()).unwrap_or(i32::MAX);
    if name.contains("hid ")
        || name.contains("usb input device")
        || name.contains("hid-compliant")
        || name.contains("generic")
        || name.starts_with("hid ")
    {
        score -= 40;
    }
    score
}

/// Loads the last persisted devices and batteries for an instant cold start.
///
/// # Errors
///
/// Returns a storage error when the database cannot be read.
pub fn load_initial_devices(storage: &Storage) -> Result<Vec<Device>, StorageError> {
    let mut devices = Vec::new();
    for row in storage.devices()? {
        let battery = battery_state(storage, &row.id)?;
        devices.push(Device {
            id: row.id.clone(),
            name: row.canonical_name.clone(),
            custom_name: row.custom_name.clone(),
            is_hidden: row.is_hidden,
            is_favorite: row.is_favorite,
            low_battery_threshold: row.low_battery_threshold,
            vendor: row.vendor.clone(),
            model: row.model.clone(),
            category: row.category,
            active_transport: row.active_transport,
            known_transports: transport_list(row.active_transport),
            parent_receiver: row.parent_receiver_id.clone(),
            connection: row.last_connection_state,
            battery,
            last_seen: repository::system_time(row.last_seen_at),
            sources: Vec::new(),
        });
    }
    devices.sort_by(|left, right| {
        left.display_name()
            .to_lowercase()
            .cmp(&right.display_name().to_lowercase())
    });
    info!(count = devices.len(), "loaded persisted devices");
    Ok(devices)
}

fn battery_state(storage: &Storage, device_id: &DeviceId) -> Result<BatteryState, StorageError> {
    let rows = storage.battery(device_id)?;
    if rows.is_empty() {
        return Ok(BatteryState::Unknown);
    }

    let now = repository::unix_millis_now();
    let mut slots = BTreeMap::new();
    let mut stale = false;
    for row in rows {
        if now.saturating_sub(row.observed_at) > STALE_AFTER_MS {
            stale = true;
        }
        if let Ok(reading) = BatteryReading::new(
            row.percent,
            row.charging,
            repository::system_time(row.observed_at),
            row.confidence,
            row.source,
        ) {
            slots.insert(row.slot, reading);
        }
    }
    if slots.is_empty() {
        return Ok(BatteryState::Unknown);
    }

    let primary = slots
        .get(&BatterySlot::Main)
        .or_else(|| slots.values().min_by_key(|reading| reading.percent()))
        .cloned()
        .expect("slots are not empty");
    Ok(BatteryState::Known {
        primary,
        slots,
        is_stale: stale,
    })
}

#[cfg(test)]
mod tests {
    use std::time::UNIX_EPOCH;

    use crate::{
        core::{battery::Confidence, device::ProviderId, identity::HardwareKey},
        providers::{Capabilities, ProviderCommand},
        storage::{Storage, repository},
    };

    use super::*;

    struct FakeProvider;

    impl ProviderWorker for FakeProvider {
        fn id(&self) -> ProviderId {
            ProviderId::new("fake")
        }

        fn capabilities(&self) -> Capabilities {
            Capabilities::default()
        }

        fn run(
            self: Box<Self>,
            commands: Receiver<ProviderCommand>,
            events: Sender<ProviderEvent>,
        ) {
            while let Ok(command) = commands.recv() {
                match command {
                    ProviderCommand::Enumerate => {
                        let mut snapshot = EndpointSnapshot::new(
                            EndpointKey::new("fake", "mouse-1"),
                            "Test mouse",
                            DeviceCategory::Mouse,
                            Transport::Ble,
                        );
                        snapshot.connection = ConnectionState::Connected;
                        snapshot
                            .add_keys([HardwareKey::WindowsContainerId("test-container".into())]);
                        let _ = events.send(ProviderEvent::EndpointsDiscovered {
                            provider: ProviderId::new("fake"),
                            snapshots: vec![snapshot.clone()],
                        });
                        let reading = BatteryReading::new(
                            64,
                            Some(false),
                            UNIX_EPOCH,
                            Confidence::High,
                            ProviderId::new("fake"),
                        )
                        .expect("reading");
                        let _ = events.send(ProviderEvent::BatteryUpdated {
                            endpoint: snapshot.key,
                            slot: BatterySlot::Main,
                            reading,
                        });
                    }
                    ProviderCommand::Refresh(_) => {}
                    ProviderCommand::Suspend => {}
                    ProviderCommand::SystemResume | ProviderCommand::Shutdown => break,
                }
            }
        }
    }

    fn temporary_storage() -> (tempfile::TempDir, Storage) {
        let directory = tempfile::tempdir().expect("temp dir");
        let path = directory.path().join("wdm.db");
        let storage = Storage::open(&path, 30).expect("storage");
        (directory, storage)
    }

    fn battery_reading(percent: u8, observed_at: SystemTime) -> BatteryReading {
        BatteryReading::new(
            percent,
            None,
            observed_at,
            Confidence::High,
            ProviderId::new("fake"),
        )
        .expect("reading")
    }

    fn test_device(id: &DeviceId, battery: BatteryState) -> Device {
        Device {
            id: id.clone(),
            name: "Test mouse".into(),
            custom_name: None,
            is_hidden: false,
            is_favorite: false,
            low_battery_threshold: None,
            vendor: None,
            model: None,
            category: DeviceCategory::Mouse,
            active_transport: Transport::Ble,
            known_transports: vec![Transport::Ble],
            parent_receiver: None,
            connection: ConnectionState::Connected,
            battery,
            last_seen: SystemTime::now(),
            sources: vec![ProviderId::new("fake")],
        }
    }

    fn wait_for_snapshot(handle: &DiscoveryHandle) -> Arc<Vec<Device>> {
        let deadline = std::time::Instant::now() + Duration::from_secs(3);
        while std::time::Instant::now() < deadline {
            if let Some(snapshot) = handle.try_recv()
                && !snapshot.is_empty()
            {
                return snapshot;
            }
            thread::sleep(Duration::from_millis(20));
        }
        panic!("discovery did not publish a snapshot");
    }

    #[test]
    fn publishes_devices_and_batteries_from_providers() {
        let (_directory, storage) = temporary_storage();
        let handle = spawn_with_providers(
            storage,
            Vec::new(),
            Duration::from_secs(60),
            vec![Box::new(FakeProvider)],
        )
        .expect("spawn");

        let snapshot = wait_for_snapshot(&handle);
        assert_eq!(snapshot.len(), 1);
        assert_eq!(snapshot[0].name, "Test mouse");
        assert_eq!(snapshot[0].connection, ConnectionState::Connected);
        match &snapshot[0].battery {
            BatteryState::Known { primary, .. } => assert_eq!(primary.percent(), 64),
            other => panic!("expected known battery, got {other:?}"),
        }
    }

    #[test]
    fn cold_start_restores_devices_and_battery() {
        let (_directory, storage) = temporary_storage();
        let writer = storage.handle().expect("writer");
        let device_id = writer
            .resolve_identity(
                &DeviceProfile::new("Persisted mouse", DeviceCategory::Mouse).with_provider("test"),
                &[HardwareKey::WindowsContainerId("persisted".into())],
            )
            .expect("identity");
        writer
            .record_battery(repository::BatteryRow {
                device_id,
                slot: BatterySlot::Main,
                percent: 42,
                charging: None,
                confidence: Confidence::High,
                source: ProviderId::new("test"),
                observed_at: repository::unix_millis_now(),
            })
            .expect("battery");
        writer.flush().expect("flush");

        let devices = load_initial_devices(&storage).expect("load");
        assert_eq!(devices.len(), 1);
        assert_eq!(devices[0].name, "Persisted mouse");
        match &devices[0].battery {
            BatteryState::Known { primary, .. } => assert_eq!(primary.percent(), 42),
            other => panic!("expected known battery, got {other:?}"),
        }
    }

    #[test]
    fn prefers_specific_names_over_generic_hid_names() {
        assert!(name_score("MX Master 3S") > name_score("HID 046D:C548"));
        assert!(name_score("MX Master 3S") > name_score("USB Input Device"));
    }

    #[test]
    fn debounces_endpoint_removal() {
        let (_directory, storage) = temporary_storage();
        let (publisher, _snapshots) = mpsc::channel();
        let mut service = DiscoveryService::new(
            storage,
            Vec::new(),
            Duration::from_secs(60),
            Vec::new(),
            publisher,
            Duration::from_millis(100),
            None,
            mpsc::channel().1,
            mpsc::channel().1,
            mpsc::channel().0,
            mpsc::channel().0,
        );

        let device_id = DeviceId::new("test-device");
        let endpoint = EndpointKey::new("fake", "endpoint-1");
        service.devices.insert(
            device_id.clone(),
            Device {
                id: device_id.clone(),
                name: "Test mouse".into(),
                custom_name: None,
                is_hidden: false,
                is_favorite: false,
                low_battery_threshold: None,
                vendor: None,
                model: None,
                category: DeviceCategory::Mouse,
                active_transport: Transport::Ble,
                known_transports: vec![Transport::Ble],
                parent_receiver: None,
                connection: ConnectionState::Connected,
                battery: BatteryState::Unknown,
                last_seen: SystemTime::now(),
                sources: vec![ProviderId::new("fake")],
            },
        );
        service
            .endpoints
            .insert(endpoint.clone(), device_id.clone());
        service
            .endpoint_states
            .insert(endpoint.clone(), ConnectionState::Connected);

        service.schedule_removal(&endpoint);
        assert!(service.endpoints.contains_key(&endpoint));

        service.flush_removals(Instant::now() + Duration::from_millis(50));
        assert_eq!(
            service.devices[&device_id].connection,
            ConnectionState::Connected
        );

        service.flush_removals(Instant::now() + Duration::from_millis(200));
        assert!(!service.endpoints.contains_key(&endpoint));
        assert_eq!(
            service.devices[&device_id].connection,
            ConnectionState::Disconnected
        );
    }

    #[test]
    fn resume_grace_defers_endpoint_removal() {
        let (_directory, storage) = temporary_storage();
        let (publisher, _snapshots) = mpsc::channel();
        let (_control_tx, control_rx) = mpsc::channel();
        let mut service = DiscoveryService::new(
            storage,
            Vec::new(),
            Duration::from_secs(60),
            Vec::new(),
            publisher,
            Duration::from_millis(40),
            None,
            control_rx,
            mpsc::channel().1,
            mpsc::channel().0,
            mpsc::channel().0,
        );

        let device_id = DeviceId::new("test-device");
        let endpoint = EndpointKey::new("ble", "endpoint-1");
        service.devices.insert(
            device_id.clone(),
            Device {
                id: device_id.clone(),
                name: "Test mouse".into(),
                custom_name: None,
                is_hidden: false,
                is_favorite: false,
                low_battery_threshold: None,
                vendor: None,
                model: None,
                category: DeviceCategory::Mouse,
                active_transport: Transport::Ble,
                known_transports: vec![Transport::Ble],
                parent_receiver: None,
                connection: ConnectionState::Connected,
                battery: BatteryState::Unknown,
                last_seen: SystemTime::now(),
                sources: vec![ProviderId::new("fake")],
            },
        );
        service
            .endpoints
            .insert(endpoint.clone(), device_id.clone());
        service
            .endpoint_states
            .insert(endpoint.clone(), ConnectionState::Connected);

        service.handle_system_event(SystemEvent::Resumed);
        service.schedule_removal(&endpoint);

        service.flush_removals(Instant::now() + Duration::from_millis(100));
        assert!(service.endpoints.contains_key(&endpoint));

        service.flush_removals(Instant::now() + Duration::from_secs(6));
        assert!(!service.endpoints.contains_key(&endpoint));
        assert_eq!(
            service.devices[&device_id].connection,
            ConnectionState::Disconnected
        );
    }

    #[test]
    fn connection_is_the_strongest_endpoint_state() {
        let (_directory, storage) = temporary_storage();
        let (publisher, _snapshots) = mpsc::channel();
        let mut service = DiscoveryService::new(
            storage,
            Vec::new(),
            Duration::from_secs(60),
            Vec::new(),
            publisher,
            Duration::from_secs(2),
            None,
            mpsc::channel().1,
            mpsc::channel().1,
            mpsc::channel().0,
            mpsc::channel().0,
        );

        let device_id = DeviceId::new("test-device");
        let connected = EndpointKey::new("hid", "usb");
        let paired = EndpointKey::new("ble", "ble");
        service
            .endpoints
            .insert(connected.clone(), device_id.clone());
        service.endpoints.insert(paired.clone(), device_id.clone());
        service
            .endpoint_states
            .insert(connected, ConnectionState::Connected);
        service
            .endpoint_states
            .insert(paired, ConnectionState::Paired);

        assert_eq!(
            service.connection_for(&device_id),
            ConnectionState::Connected
        );
    }

    #[test]
    fn removal_keeps_the_cached_battery_and_marks_it_stale() {
        let (_directory, storage) = temporary_storage();
        let (publisher, _snapshots) = mpsc::channel();
        let mut service = DiscoveryService::new(
            storage,
            Vec::new(),
            Duration::from_secs(60),
            Vec::new(),
            publisher,
            Duration::from_secs(2),
            None,
            mpsc::channel().1,
            mpsc::channel().1,
            mpsc::channel().0,
            mpsc::channel().0,
        );

        let device_id = DeviceId::new("test-device");
        let endpoint = EndpointKey::new("ble", "endpoint-1");
        service.devices.insert(
            device_id.clone(),
            test_device(
                &device_id,
                BatteryState::known(battery_reading(64, SystemTime::now())),
            ),
        );
        service
            .endpoints
            .insert(endpoint.clone(), device_id.clone());
        service
            .endpoint_states
            .insert(endpoint.clone(), ConnectionState::Connected);

        service.remove_endpoint(&endpoint);

        let device = &service.devices[&device_id];
        assert_eq!(device.connection, ConnectionState::Disconnected);
        match &device.battery {
            BatteryState::Known {
                primary, is_stale, ..
            } => {
                assert_eq!(primary.percent(), 64);
                assert!(*is_stale);
            }
            other => panic!("expected a cached known battery, got {other:?}"),
        }
    }

    #[test]
    fn fresher_medium_reading_does_not_override_fresh_high_confidence() {
        let (_directory, storage) = temporary_storage();
        let (publisher, _snapshots) = mpsc::channel();
        let mut service = DiscoveryService::new(
            storage,
            Vec::new(),
            Duration::from_secs(60),
            Vec::new(),
            publisher,
            Duration::from_secs(2),
            None,
            mpsc::channel().1,
            mpsc::channel().1,
            mpsc::channel().0,
            mpsc::channel().0,
        );

        let device_id = DeviceId::new("test-device");
        let endpoint = EndpointKey::new("ble", "endpoint-1");
        service.devices.insert(
            device_id.clone(),
            test_device(
                &device_id,
                BatteryState::known(battery_reading(80, SystemTime::now())),
            ),
        );
        service
            .endpoints
            .insert(endpoint.clone(), device_id.clone());

        let medium = BatteryReading::new(
            60,
            None,
            SystemTime::now(),
            Confidence::Medium,
            ProviderId::new("windows_pnp"),
        )
        .expect("reading");
        service.apply_battery(&endpoint, BatterySlot::Main, medium);
        assert_eq!(
            service.devices[&device_id]
                .battery
                .primary()
                .map(BatteryReading::percent),
            Some(80)
        );

        let high = battery_reading(79, SystemTime::now());
        service.apply_battery(&endpoint, BatterySlot::Main, high);
        assert_eq!(
            service.devices[&device_id]
                .battery
                .primary()
                .map(BatteryReading::percent),
            Some(79)
        );
    }

    #[test]
    fn old_battery_readings_become_stale() {
        let (_directory, storage) = temporary_storage();
        let (publisher, _snapshots) = mpsc::channel();
        let mut service = DiscoveryService::new(
            storage,
            Vec::new(),
            Duration::from_secs(60),
            Vec::new(),
            publisher,
            Duration::from_secs(2),
            None,
            mpsc::channel().1,
            mpsc::channel().1,
            mpsc::channel().0,
            mpsc::channel().0,
        );

        let device_id = DeviceId::new("test-device");
        service.devices.insert(
            device_id.clone(),
            test_device(
                &device_id,
                BatteryState::known(battery_reading(
                    44,
                    SystemTime::now() - STALE_TTL - Duration::from_secs(1),
                )),
            ),
        );

        service.mark_expired_batteries();

        assert!(matches!(
            service.devices[&device_id].battery,
            BatteryState::Known { is_stale: true, .. }
        ));
    }

    #[test]
    fn ui_commands_rename_and_hide_devices() {
        let (_directory, storage) = temporary_storage();
        let (publisher, _snapshots) = mpsc::channel();
        let mut service = DiscoveryService::new(
            storage,
            Vec::new(),
            Duration::from_secs(60),
            Vec::new(),
            publisher,
            Duration::from_millis(10),
            None,
            mpsc::channel().1,
            mpsc::channel().1,
            mpsc::channel().0,
            mpsc::channel().0,
        );

        let device_id = DeviceId::new("test-device");
        service.devices.insert(
            device_id.clone(),
            test_device(&device_id, BatteryState::Unknown),
        );

        service.apply_ui_command(UiCommand::Rename {
            device_id: device_id.clone(),
            name: Some("My mouse".into()),
        });
        assert_eq!(
            service.devices[&device_id].custom_name.as_deref(),
            Some("My mouse")
        );

        service.apply_ui_command(UiCommand::SetHidden {
            device_id: device_id.clone(),
            hidden: true,
        });
        assert!(service.devices[&device_id].is_hidden);
    }

    #[test]
    fn answers_alias_requests_for_a_device() {
        let (_directory, storage) = temporary_storage();
        let device_id = storage
            .handle()
            .expect("writer")
            .resolve_identity(
                &DeviceProfile::new("Test mouse", DeviceCategory::Mouse),
                &[HardwareKey::WindowsContainerId("container".into())],
            )
            .expect("identity");
        storage.handle().expect("writer").flush().expect("flush");

        let (alias_tx, alias_rx) = mpsc::channel();
        let (publisher, _snapshots) = mpsc::channel();
        let mut service = DiscoveryService::new(
            storage,
            Vec::new(),
            Duration::from_secs(60),
            Vec::new(),
            publisher,
            Duration::from_millis(10),
            None,
            mpsc::channel().1,
            mpsc::channel().1,
            alias_tx,
            mpsc::channel().0,
        );

        service.apply_ui_command(UiCommand::RequestAliases {
            device_id: device_id.clone(),
        });
        let response = alias_rx
            .recv_timeout(Duration::from_secs(1))
            .expect("alias response");
        assert_eq!(response.device_id, device_id);
        assert_eq!(response.aliases.len(), 1);
        assert_eq!(response.aliases[0].key_type, "container_id");
    }

    #[test]
    fn persists_and_lists_notification_states() {
        let (_directory, storage) = temporary_storage();
        let device_id = storage
            .handle()
            .expect("writer")
            .resolve_identity(
                &DeviceProfile::new("Test mouse", DeviceCategory::Mouse),
                &[HardwareKey::WindowsContainerId("container-n".into())],
            )
            .expect("identity");
        storage.handle().expect("writer").flush().expect("flush");

        let (notify_tx, notify_rx) = mpsc::channel();
        let (publisher, _snapshots) = mpsc::channel();
        let mut service = DiscoveryService::new(
            storage,
            Vec::new(),
            Duration::from_secs(60),
            Vec::new(),
            publisher,
            Duration::from_millis(10),
            None,
            mpsc::channel().1,
            mpsc::channel().1,
            mpsc::channel().0,
            notify_tx,
        );

        let row = crate::storage::repository::NotificationStateRow {
            device_id: device_id.clone(),
            slot: crate::core::battery::BatterySlot::Main,
            alert_kind: crate::storage::repository::AlertKind::LowBattery,
            is_armed: false,
            last_triggered_at: Some(123),
            last_triggered_pct: Some(15),
        };
        service.apply_ui_command(UiCommand::PutNotificationState(row.clone()));
        service
            .storage
            .handle()
            .expect("writer")
            .flush()
            .expect("flush");
        service.apply_ui_command(UiCommand::RequestNotificationStates);

        let states = notify_rx
            .recv_timeout(Duration::from_secs(1))
            .expect("notification states");
        assert_eq!(states, vec![row]);
    }

    #[test]
    fn links_receiver_children_to_their_dongle() {
        let (_directory, storage) = temporary_storage();
        let (publisher, _snapshots) = mpsc::channel();
        let mut service = DiscoveryService::new(
            storage,
            Vec::new(),
            Duration::from_secs(60),
            Vec::new(),
            publisher,
            Duration::from_millis(10),
            None,
            mpsc::channel().1,
            mpsc::channel().1,
            mpsc::channel().0,
            mpsc::channel().0,
        );

        let receiver_key = EndpointKey::new("hid", "receiver-1");
        let mut receiver = EndpointSnapshot::new(
            receiver_key.clone(),
            "USB Receiver",
            DeviceCategory::Receiver,
            Transport::UsbHid,
        );
        receiver.connection = ConnectionState::Connected;
        receiver.add_keys([HardwareKey::WindowsContainerId("receiver".into())]);
        service.apply_snapshot(receiver);

        let child_key = EndpointKey::new("hid", "receiver-1#2");
        let mut child = EndpointSnapshot::new(
            child_key.clone(),
            "MX Master 3S",
            DeviceCategory::Mouse,
            Transport::UsbReceiver24Ghz,
        );
        child.receiver_slot = Some(2);
        child.parent_receiver = Some(receiver_key.clone());
        child.connection = ConnectionState::Connected;
        child.add_keys([HardwareKey::ReceiverChild {
            receiver_key: "receiver-1".into(),
            slot: 2,
        }]);
        service.apply_snapshot(child);

        let receiver_id = service.endpoints[&receiver_key].clone();
        let child_id = service.endpoints[&child_key].clone();
        assert_ne!(receiver_id, child_id);
        assert_eq!(
            service.devices[&child_id].parent_receiver.as_ref(),
            Some(&receiver_id)
        );
    }
}
