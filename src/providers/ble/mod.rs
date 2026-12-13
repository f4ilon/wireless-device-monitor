//! Bluetooth Low Energy discovery through btleplug.

use std::{
    collections::HashMap,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, Sender},
    },
    thread,
    time::Duration,
};

use btleplug::{
    api::{Central, CentralState, Manager as _, Peripheral as _, ScanFilter},
    platform::Manager,
};
use tokio::sync::{mpsc as tokio_mpsc, watch};
use tracing::{debug, warn};

use crate::{
    core::{
        connection::ConnectionState,
        device::{ProviderId, Transport},
        identity::{EndpointKey, HardwareKey},
    },
    providers::{
        Capabilities, EndpointSnapshot, ProviderCommand, ProviderError, ProviderEvent,
        ProviderWorker,
    },
};

pub const PROVIDER_ID: &str = "ble";
const SCAN_INTERVAL: Duration = Duration::from_secs(10);
const SCAN_WINDOW: Duration = Duration::from_millis(1500);

/// Blocking provider facade around btleplug's async scanner.
pub struct BleProvider;

impl ProviderWorker for BleProvider {
    fn id(&self) -> ProviderId {
        ProviderId::new(PROVIDER_ID)
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities::default()
    }

    fn run(self: Box<Self>, commands: Receiver<ProviderCommand>, events: Sender<ProviderEvent>) {
        let (trigger_tx, trigger_rx) = tokio_mpsc::unbounded_channel();
        let (stop_tx, stop_rx) = watch::channel(false);
        let scanner_events = events.clone();
        let stop = Arc::new(AtomicBool::new(false));

        let scanner = thread::Builder::new()
            .name("wdm-ble-scan".to_owned())
            .spawn({
                let stop = Arc::clone(&stop);
                move || {
                    let runtime = tokio::runtime::Builder::new_current_thread()
                        .enable_all()
                        .build();
                    match runtime {
                        Ok(runtime) => {
                            runtime.block_on(scan_loop(scanner_events, trigger_rx, stop_rx, stop))
                        }
                        Err(error) => {
                            warn!(%error, "failed to create the BLE runtime");
                        }
                    }
                }
            });

        while let Ok(command) = commands.recv() {
            match command {
                ProviderCommand::Enumerate | ProviderCommand::SystemResume => {
                    let _ = trigger_tx.send(());
                }
                ProviderCommand::Refresh(_) => {}
                ProviderCommand::Suspend => {}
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

async fn scan_loop(
    events: Sender<ProviderEvent>,
    mut trigger: tokio_mpsc::UnboundedReceiver<()>,
    mut stop: watch::Receiver<bool>,
    stop_flag: Arc<AtomicBool>,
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
    loop {
        if stop_flag.load(Ordering::Relaxed) || *stop.borrow() {
            break;
        }

        match scan_once(&manager).await {
            Ok(snapshots) => {
                last_error = None;
                debug!(count = snapshots.len(), "BLE scan finished");
                let _ = events.send(ProviderEvent::EndpointsDiscovered {
                    provider: ProviderId::new(PROVIDER_ID),
                    snapshots,
                });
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
            Some(()) = trigger.recv() => {}
            result = stop.changed() => {
                if result.is_err() || *stop.borrow() {
                    break;
                }
            }
        }
    }
}

async fn scan_once(manager: &Manager) -> Result<Vec<EndpointSnapshot>, String> {
    let adapters = manager
        .adapters()
        .await
        .map_err(|error| format!("failed to list BLE adapters: {error}"))?;

    let mut found: HashMap<String, EndpointSnapshot> = HashMap::new();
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
            let connected = peripheral.is_connected().await.unwrap_or(false);
            found.insert(address.clone(), snapshot(address, name, connected));
        }

        adapter
            .stop_scan()
            .await
            .map_err(|error| format!("failed to stop BLE scan: {error}"))?;
    }

    Ok(found.into_values().collect())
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
        let snapshots = runtime
            .block_on(async {
                let manager = Manager::new().await.expect("manager");
                scan_once(&manager).await
            })
            .expect("scan");
        for snapshot in snapshots {
            println!("{} {:?}", snapshot.name, snapshot.connection);
        }
    }
}
