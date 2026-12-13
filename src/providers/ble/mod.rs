//! Bluetooth Low Energy discovery and Battery Service reads through btleplug.

use std::{
    collections::{HashMap, HashSet},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, Sender},
    },
    thread,
    time::{Duration, Instant, SystemTime},
};

use btleplug::{
    api::{
        Central, CentralState, Manager as _, Peripheral as _, RetrievePeripheralsOptions,
        ScanFilter,
    },
    platform::{Manager, Peripheral},
};
use futures_util::StreamExt;
use tokio::sync::{mpsc as tokio_mpsc, watch};
use tracing::{debug, warn};

use crate::{
    core::{
        battery::{BatteryReading, BatterySlot, Confidence},
        connection::ConnectionState,
        device::{ProviderId, Transport},
        identity::{EndpointKey, HardwareKey},
    },
    providers::{
        Capabilities, EndpointSnapshot, ProviderCommand, ProviderError, ProviderEvent,
        ProviderWorker,
    },
};

pub mod battery_service;

pub const PROVIDER_ID: &str = "ble";
const SCAN_INTERVAL: Duration = Duration::from_secs(10);
const SCAN_WINDOW: Duration = Duration::from_millis(1500);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(3);
const BATTERY_TIMEOUT: Duration = Duration::from_secs(3);
const DEFAULT_BATTERY_INTERVAL: Duration = Duration::from_secs(5 * 60);

/// Blocking provider facade around btleplug's async scanner.
pub struct BleProvider {
    battery_interval: Duration,
}

impl BleProvider {
    /// Creates a provider that re-reads connected batteries at `interval`.
    #[must_use]
    pub fn new(battery_interval: Duration) -> Self {
        Self { battery_interval }
    }
}

impl Default for BleProvider {
    fn default() -> Self {
        Self::new(DEFAULT_BATTERY_INTERVAL)
    }
}

impl ProviderWorker for BleProvider {
    fn id(&self) -> ProviderId {
        ProviderId::new(PROVIDER_ID)
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities {
            push_events: true,
            safe_query: true,
            battery_service: true,
        }
    }

    fn run(self: Box<Self>, commands: Receiver<ProviderCommand>, events: Sender<ProviderEvent>) {
        let (trigger_tx, trigger_rx) = tokio_mpsc::unbounded_channel();
        let (stop_tx, stop_rx) = watch::channel(false);
        let scanner_events = events.clone();
        let stop = Arc::new(AtomicBool::new(false));
        let paused = Arc::new(AtomicBool::new(false));

        let scanner = thread::Builder::new()
            .name("wdm-ble-scan".to_owned())
            .spawn({
                let stop = Arc::clone(&stop);
                let paused = Arc::clone(&paused);
                move || {
                    let runtime = tokio::runtime::Builder::new_current_thread()
                        .enable_all()
                        .build();
                    match runtime {
                        Ok(runtime) => runtime.block_on(scan_loop(
                            scanner_events,
                            trigger_rx,
                            stop_rx,
                            stop,
                            paused,
                            self.battery_interval,
                        )),
                        Err(error) => {
                            warn!(%error, "failed to create the BLE runtime");
                        }
                    }
                }
            });

        while let Ok(command) = commands.recv() {
            match command {
                ProviderCommand::Enumerate => {
                    let _ = trigger_tx.send(BleTrigger::Scan);
                }
                ProviderCommand::Refresh(endpoint) => {
                    if let Some(address) = endpoint.native_id.strip_prefix("ble:") {
                        let _ = trigger_tx.send(BleTrigger::Refresh(address.to_owned()));
                    }
                }
                ProviderCommand::Suspend => paused.store(true, Ordering::Relaxed),
                ProviderCommand::SystemResume => {
                    paused.store(false, Ordering::Relaxed);
                    let _ = trigger_tx.send(BleTrigger::Scan);
                }
                ProviderCommand::Shutdown => break,
            }
        }

        let _ = stop_tx.send(true);
        stop.store(true, Ordering::Relaxed);
        match scanner {
            Ok(scanner) => {
                let _ = scanner.join();
            }
            Err(error) => warn!(%error, "failed to start the BLE scanner thread"),
        }
    }
}

enum BleTrigger {
    Scan,
    Refresh(String),
}

struct ConnectedPeripheral {
    peripheral: Peripheral,
    snapshot: EndpointSnapshot,
}

struct ScanOutcome {
    snapshots: Vec<EndpointSnapshot>,
    /// Peripherals that Windows already keeps connected and that expose the
    /// standard Battery Service. Only these devices are read; the provider
    /// never wakes a sleeping peripheral just to poll its charge.
    connected: HashMap<String, ConnectedPeripheral>,
    /// `false` keeps the previously retrieved list alive when WinRT fails
    /// transiently, so connected devices do not flicker out of the UI.
    retrieval_ok: bool,
}

async fn scan_loop(
    events: Sender<ProviderEvent>,
    mut trigger: tokio_mpsc::UnboundedReceiver<BleTrigger>,
    mut stop: watch::Receiver<bool>,
    stop_flag: Arc<AtomicBool>,
    paused: Arc<AtomicBool>,
    battery_interval: Duration,
) {
    let manager = match Manager::new().await {
        Ok(manager) => manager,
        Err(error) => {
            let _ = events.send(ProviderEvent::ProviderDiagnostic {
                provider: ProviderId::new(PROVIDER_ID),
                error: ProviderError::new(format!("BLE manager failed: {error}")),
            });
            return;
        }
    };

    let mut last_error = None;
    let mut battery_tasks: HashMap<String, tokio::task::JoinHandle<()>> = HashMap::new();
    let mut last_attempt: HashMap<String, Instant> = HashMap::new();
    let mut retrieved: HashMap<String, ConnectedPeripheral> = HashMap::new();

    loop {
        if stop_flag.load(Ordering::Relaxed) || *stop.borrow() {
            break;
        }

        if paused.load(Ordering::Relaxed) {
            tokio::select! {
                () = tokio::time::sleep(Duration::from_millis(500)) => {}
                Some(_) = trigger.recv() => {}
                result = stop.changed() => {
                    if result.is_err() || *stop.borrow() {
                        break;
                    }
                }
            }
            continue;
        }

        let mut refresh = None;
        match scan_once(&manager).await {
            Ok(outcome) => {
                last_error = None;
                if outcome.retrieval_ok {
                    retrieved = outcome.connected;
                }
                let connected: HashSet<String> = retrieved.keys().cloned().collect();
                battery_tasks.retain(|address, handle| {
                    if handle.is_finished() || !connected.contains(address) {
                        handle.abort();
                        false
                    } else {
                        true
                    }
                });
                last_attempt.retain(|address, _| connected.contains(address));

                let mut snapshots = outcome.snapshots;
                for device in retrieved.values() {
                    match snapshots
                        .iter_mut()
                        .find(|snapshot| snapshot.key == device.snapshot.key)
                    {
                        Some(snapshot) => snapshot.connection = ConnectionState::Connected,
                        None => snapshots.push(device.snapshot.clone()),
                    }
                }
                debug!(
                    count = snapshots.len(),
                    connected = retrieved.len(),
                    "BLE scan finished"
                );
                let _ = events.send(ProviderEvent::EndpointsDiscovered {
                    provider: ProviderId::new(PROVIDER_ID),
                    snapshots,
                });

                for (address, device) in &retrieved {
                    if battery_tasks.contains_key(address) {
                        continue;
                    }
                    if last_attempt
                        .get(address)
                        .is_some_and(|at| at.elapsed() < battery_interval)
                    {
                        continue;
                    }
                    last_attempt.insert(address.clone(), Instant::now());
                    let events = events.clone();
                    let handle = tokio::spawn(monitor_battery(
                        device.peripheral.clone(),
                        events,
                        battery_interval,
                    ));
                    battery_tasks.insert(address.clone(), handle);
                }
            }
            Err(error) => {
                if last_error.as_deref() != Some(error.as_str()) {
                    let _ = events.send(ProviderEvent::ProviderDiagnostic {
                        provider: ProviderId::new(PROVIDER_ID),
                        error: ProviderError::new(error.clone()),
                    });
                    last_error = Some(error);
                }
            }
        }

        tokio::select! {
            () = tokio::time::sleep(SCAN_INTERVAL) => {}
            Some(trigger) = trigger.recv() => {
                if let BleTrigger::Refresh(address) = trigger {
                    refresh = Some(address);
                }
            }
            result = stop.changed() => {
                if result.is_err() || *stop.borrow() {
                    break;
                }
            }
        }

        if let Some(address) = refresh {
            last_attempt.remove(&address);
        }
    }

    for (_, handle) in battery_tasks {
        handle.abort();
    }
}

async fn scan_once(manager: &Manager) -> Result<ScanOutcome, String> {
    let adapters = manager
        .adapters()
        .await
        .map_err(|error| format!("failed to list BLE adapters: {error}"))?;

    let mut found: HashMap<String, EndpointSnapshot> = HashMap::new();
    let mut connected: HashMap<String, ConnectedPeripheral> = HashMap::new();
    let mut retrieval_ok = true;

    for adapter in adapters {
        match adapter.adapter_state().await {
            Ok(CentralState::PoweredOn) => {}
            Ok(state) => {
                debug!(?state, "BLE adapter is not powered on; skipping scan");
                continue;
            }
            Err(error) => {
                return Err(format!("failed to read BLE adapter state: {error}"));
            }
        }

        adapter
            .start_scan(ScanFilter::default())
            .await
            .map_err(|error| format!("failed to start BLE scan: {error}"))?;
        tokio::time::sleep(SCAN_WINDOW).await;

        let peripherals = match adapter.peripherals().await {
            Ok(peripherals) => peripherals,
            Err(error) => {
                let _ = adapter.stop_scan().await;
                return Err(format!("failed to list BLE peripherals: {error}"));
            }
        };
        for peripheral in peripherals {
            let address = peripheral.address().to_string().to_lowercase();
            let name = peripheral
                .properties()
                .await
                .ok()
                .flatten()
                .and_then(|properties| properties.local_name.or(properties.advertisement_name));
            let Some(name) = name.filter(|name| !name.trim().is_empty()) else {
                continue;
            };
            let is_connected = peripheral.is_connected().await.unwrap_or(false);
            found.insert(address.clone(), snapshot(address, name, is_connected));
        }

        adapter
            .stop_scan()
            .await
            .map_err(|error| format!("failed to stop BLE scan: {error}"))?;

        // WinRT can list devices that are connected by Windows itself. The
        // Battery Service selector keeps us away from unrelated peripherals
        // and from devices that are asleep or out of range.
        match adapter
            .retrieve_peripherals(RetrievePeripheralsOptions {
                identifiers: None,
                services: Some(vec![battery_service::BATTERY_SERVICE_UUID]),
            })
            .await
        {
            Ok(peripherals) => {
                for peripheral in peripherals {
                    let address = peripheral.address().to_string().to_lowercase();
                    let entry = found.entry(address.clone()).or_insert_with(|| {
                        snapshot(address.clone(), "Bluetooth LE device".to_owned(), true)
                    });
                    entry.connection = ConnectionState::Connected;
                    let entry = entry.clone();
                    connected.insert(
                        address,
                        ConnectedPeripheral {
                            peripheral,
                            snapshot: entry,
                        },
                    );
                }
            }
            Err(error) => {
                retrieval_ok = false;
                debug!(%error, "connected BLE battery retrieval is unavailable");
            }
        }
    }

    Ok(ScanOutcome {
        snapshots: found.into_values().collect(),
        connected,
        retrieval_ok,
    })
}

async fn monitor_battery(
    peripheral: Peripheral,
    events: Sender<ProviderEvent>,
    refresh_interval: Duration,
) {
    let address = peripheral.address().to_string().to_lowercase();
    match tokio::time::timeout(CONNECT_TIMEOUT, peripheral.connect()).await {
        Ok(Ok(())) => {}
        Ok(Err(error)) => {
            debug!(%address, %error, "BLE battery read: connect failed");
            return;
        }
        Err(_) => {
            debug!(%address, "BLE battery read: connect timed out");
            return;
        }
    }

    let endpoint = EndpointKey::new(PROVIDER_ID, format!("ble:{address}"));
    let _ = read_and_publish(&peripheral, &events, &endpoint).await;

    if let Ok(Some(properties)) = peripheral.properties().await
        && let Some(name) = properties
            .local_name
            .or(properties.advertisement_name)
            .filter(|name| !name.trim().is_empty())
    {
        let _ = events.send(ProviderEvent::EndpointUpdated(snapshot(
            address.clone(),
            name,
            true,
        )));
    }

    match tokio::time::timeout(
        BATTERY_TIMEOUT,
        battery_service::notification_stream(&peripheral),
    )
    .await
    {
        Ok(Ok(Some(mut stream))) => loop {
            tokio::select! {
                notification = stream.next() => {
                    let Some(notification) = notification else {
                        break;
                    };
                    if notification.uuid == battery_service::BATTERY_LEVEL_UUID
                        && let Some(level) = battery_service::parse_level(&notification.value)
                    {
                        publish_level(&events, &endpoint, level);
                    }
                }
                () = tokio::time::sleep(refresh_interval) => {
                    if read_and_publish(&peripheral, &events, &endpoint).await.is_err() {
                        break;
                    }
                }
            }
        },
        _ => {
            // No notifications: fall back to a periodic read for as long as
            // the device stays connected.
            loop {
                tokio::time::sleep(refresh_interval).await;
                if read_and_publish(&peripheral, &events, &endpoint)
                    .await
                    .is_err()
                {
                    break;
                }
            }
        }
    }
}

async fn read_and_publish(
    peripheral: &Peripheral,
    events: &Sender<ProviderEvent>,
    endpoint: &EndpointKey,
) -> Result<(), ()> {
    match tokio::time::timeout(BATTERY_TIMEOUT, battery_service::read_level(peripheral)).await {
        Ok(Ok(Some(level))) => {
            publish_level(events, endpoint, level);
            Ok(())
        }
        Ok(Ok(None)) => {
            debug!(endpoint = %endpoint.native_id, "battery level is not available");
            Err(())
        }
        Ok(Err(error)) => {
            debug!(endpoint = %endpoint.native_id, %error, "battery read failed");
            Err(())
        }
        Err(_) => {
            debug!(endpoint = %endpoint.native_id, "battery read timed out");
            Err(())
        }
    }
}

fn publish_level(events: &Sender<ProviderEvent>, endpoint: &EndpointKey, level: u8) {
    let Ok(reading) = BatteryReading::new(
        level,
        None,
        SystemTime::now(),
        Confidence::High,
        ProviderId::new(PROVIDER_ID),
    ) else {
        return;
    };
    let _ = events.send(ProviderEvent::BatteryUpdated {
        endpoint: endpoint.clone(),
        slot: BatterySlot::Main,
        reading,
    });
}

fn snapshot(address: String, name: String, connected: bool) -> EndpointSnapshot {
    let mut snapshot = EndpointSnapshot::new(
        EndpointKey::new(PROVIDER_ID, format!("ble:{address}")),
        name.clone(),
        crate::providers::windows::category_for(&name, None),
        Transport::Ble,
    );
    snapshot.connection = if connected {
        ConnectionState::Connected
    } else {
        ConnectionState::Paired
    };
    snapshot.add_keys([HardwareKey::BluetoothMac(address)]);
    snapshot
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::device::DeviceCategory;

    #[test]
    fn snapshot_uses_bluetooth_mac_and_paired_state() {
        let snapshot = snapshot(
            "aa:bb:cc:dd:ee:ff".into(),
            "WH-1000XM5 Headset".into(),
            false,
        );
        assert_eq!(snapshot.name, "WH-1000XM5 Headset");
        assert_eq!(snapshot.transport, Transport::Ble);
        assert_eq!(snapshot.connection, ConnectionState::Paired);
        assert!(snapshot.hardware_keys.iter().any(
            |key| matches!(key, HardwareKey::BluetoothMac(value) if value == "aa:bb:cc:dd:ee:ff")
        ));
        assert_eq!(snapshot.category, DeviceCategory::Headset);
    }

    #[test]
    fn connected_peripherals_are_marked_connected() {
        let snapshot = snapshot("11:22:33:44:55:66".into(), "MX Anywhere Mouse".into(), true);
        assert_eq!(snapshot.connection, ConnectionState::Connected);
        assert_eq!(snapshot.category, DeviceCategory::Mouse);
    }

    #[test]
    #[ignore = "requires a Bluetooth adapter"]
    fn scans_real_adapter() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        let outcome = runtime
            .block_on(async {
                let manager = Manager::new().await.expect("manager");
                scan_once(&manager).await
            })
            .expect("scan");
        for snapshot in outcome.snapshots {
            println!("{} {:?}", snapshot.name, snapshot.connection);
        }
        for (address, device) in outcome.connected {
            println!("connected {} ({:?})", address, device.peripheral);
        }
    }
}
