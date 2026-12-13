//! Provider lifecycle and endpoint snapshot aggregation.

use std::{
    collections::{BTreeMap, HashMap},
    sync::mpsc::{self, Receiver, Sender},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use thiserror::Error;
use tracing::{debug, warn};

use crate::{
    core::{
        battery::{BatteryReading, BatterySlot},
        connection::ConnectionState,
        device::ProviderId,
        identity::EndpointKey,
    },
    providers::{Capabilities, EndpointSnapshot, ProviderCommand, ProviderEvent, ProviderWorker},
};

/// Errors produced while managing provider workers.
#[derive(Debug, Error)]
pub enum ManagerError {
    #[error("failed to start provider {provider}: {source}")]
    Spawn {
        provider: ProviderId,
        #[source]
        source: std::io::Error,
    },
    #[error("provider is already registered: {0}")]
    DuplicateProvider(ProviderId),
    #[error("provider is not registered: {0}")]
    UnknownProvider(ProviderId),
}

struct WorkerHandle {
    capabilities: Capabilities,
    commands: Sender<ProviderCommand>,
    thread: Option<JoinHandle<()>>,
}

/// Coordinates provider workers and keeps their latest endpoint snapshots.
pub struct ProviderManager {
    events: Receiver<ProviderEvent>,
    events_tx: Sender<ProviderEvent>,
    workers: HashMap<ProviderId, WorkerHandle>,
    snapshots: HashMap<EndpointKey, EndpointSnapshot>,
    batteries: HashMap<EndpointKey, BTreeMap<BatterySlot, BatteryReading>>,
    diagnostics: Vec<(ProviderId, crate::providers::ProviderError)>,
    poll_interval: Duration,
    next_poll: Instant,
}

impl ProviderManager {
    #[must_use]
    pub fn new(poll_interval: Duration) -> Self {
        let (events_tx, events) = mpsc::channel();
        Self {
            events,
            events_tx,
            workers: HashMap::new(),
            snapshots: HashMap::new(),
            batteries: HashMap::new(),
            diagnostics: Vec::new(),
            poll_interval,
            next_poll: Instant::now() + poll_interval,
        }
    }

    /// Starts a provider worker on its own OS thread.
    ///
    /// # Errors
    ///
    /// Returns an error when the provider is already registered or its thread
    /// cannot be spawned.
    pub fn register(
        &mut self,
        worker: Box<dyn ProviderWorker>,
    ) -> Result<ProviderId, ManagerError> {
        let provider = worker.id();
        if self.workers.contains_key(&provider) {
            return Err(ManagerError::DuplicateProvider(provider));
        }

        let capabilities = worker.capabilities();
        let (commands, command_rx) = mpsc::channel();
        let events = self.events_tx.clone();
        let thread_name = format!("wdm-provider-{provider}");
        let thread = thread::Builder::new()
            .name(thread_name)
            .spawn(move || worker.run(command_rx, events))
            .map_err(|source| ManagerError::Spawn {
                provider: provider.clone(),
                source,
            })?;

        self.workers.insert(
            provider.clone(),
            WorkerHandle {
                capabilities,
                commands,
                thread: Some(thread),
            },
        );
        Ok(provider)
    }

    /// Asks every provider to enumerate its endpoints.
    pub fn enumerate(&self) {
        self.broadcast(ProviderCommand::Enumerate);
    }

    /// Pauses provider polling before the OS suspends.
    pub fn suspend(&self) {
        self.broadcast(ProviderCommand::Suspend);
    }

    /// Resumes providers after the OS wakes up.
    pub fn resume(&self) {
        self.broadcast(ProviderCommand::SystemResume);
    }

    fn broadcast(&self, command: ProviderCommand) {
        for handle in self.workers.values() {
            let _ = handle.commands.send(command.clone());
        }
    }

    /// Asks the owner of `endpoint` to refresh it.
    ///
    /// # Errors
    ///
    /// Returns an error when the provider is unknown or has stopped.
    pub fn refresh(&self, endpoint: &EndpointKey) -> Result<(), ManagerError> {
        let handle = self
            .workers
            .get(&endpoint.provider)
            .ok_or_else(|| ManagerError::UnknownProvider(endpoint.provider.clone()))?;
        handle
            .commands
            .send(ProviderCommand::Refresh(endpoint.clone()))
            .map_err(|_| ManagerError::UnknownProvider(endpoint.provider.clone()))
    }

    /// Drains provider events and runs the periodic fallback poll.
    pub fn tick(&mut self) -> Vec<ProviderEvent> {
        let events = self.drain();
        let now = Instant::now();
        if now >= self.next_poll {
            self.schedule_refreshes();
            self.next_poll = now + self.poll_interval;
        }
        events
    }

    /// Drains pending events without scheduling polls.
    pub fn drain(&mut self) -> Vec<ProviderEvent> {
        let mut events = Vec::new();
        while let Ok(event) = self.events.try_recv() {
            self.apply(&event);
            events.push(event);
        }
        events
    }

    /// Latest snapshot of one endpoint.
    #[must_use]
    pub fn snapshot(&self, endpoint: &EndpointKey) -> Option<&EndpointSnapshot> {
        self.snapshots.get(endpoint)
    }

    /// All known endpoint snapshots.
    pub fn snapshots(&self) -> impl Iterator<Item = &EndpointSnapshot> {
        self.snapshots.values()
    }

    /// Latest battery reading for one endpoint and slot.
    #[must_use]
    pub fn battery(&self, endpoint: &EndpointKey, slot: BatterySlot) -> Option<&BatteryReading> {
        self.batteries
            .get(endpoint)
            .and_then(|slots| slots.get(&slot))
    }

    /// Non-fatal provider diagnostics.
    #[must_use]
    pub fn diagnostics(&self) -> &[(ProviderId, crate::providers::ProviderError)] {
        &self.diagnostics
    }

    /// Number of active provider workers.
    #[must_use]
    pub fn provider_count(&self) -> usize {
        self.workers.len()
    }

    fn apply(&mut self, event: &ProviderEvent) {
        match event {
            ProviderEvent::EndpointsDiscovered { snapshots, .. } => {
                for snapshot in snapshots {
                    self.upsert_snapshot(snapshot.clone());
                }
            }
            ProviderEvent::EndpointUpdated(snapshot) => {
                self.upsert_snapshot(snapshot.clone());
            }
            ProviderEvent::EndpointRemoved(endpoint) => {
                self.snapshots.remove(endpoint);
                self.batteries.remove(endpoint);
            }
            ProviderEvent::BatteryUpdated {
                endpoint,
                slot,
                reading,
            } => {
                self.batteries
                    .entry(endpoint.clone())
                    .or_default()
                    .insert(*slot, reading.clone());
            }
            ProviderEvent::ProviderDiagnostic { provider, error } => {
                warn!(%provider, error = %error.message, "provider diagnostic");
                self.diagnostics.push((provider.clone(), error.clone()));
            }
        }
    }

    fn upsert_snapshot(&mut self, snapshot: EndpointSnapshot) {
        if let Some(existing) = self.snapshots.get_mut(&snapshot.key) {
            let mut keys = existing.hardware_keys.clone();
            for key in &snapshot.hardware_keys {
                if !keys.contains(key) {
                    keys.push(key.clone());
                }
            }
            *existing = snapshot;
            existing.hardware_keys = keys;
            debug!(endpoint = %existing.key.native_id, "endpoint snapshot updated");
        } else {
            debug!(endpoint = %snapshot.key.native_id, "endpoint discovered");
            self.snapshots.insert(snapshot.key.clone(), snapshot);
        }
    }

    fn schedule_refreshes(&self) {
        if self.poll_interval.is_zero() {
            return;
        }

        for snapshot in self.snapshots.values() {
            if snapshot.connection != ConnectionState::Connected {
                continue;
            }
            let Some(handle) = self.workers.get(&snapshot.key.provider) else {
                continue;
            };
            if handle.capabilities.push_events || !handle.capabilities.safe_query {
                continue;
            }
            if handle
                .commands
                .send(ProviderCommand::Refresh(snapshot.key.clone()))
                .is_err()
            {
                warn!(provider = %snapshot.key.provider, "provider stopped during refresh");
            }
        }
    }
}

impl Drop for ProviderManager {
    fn drop(&mut self) {
        for handle in self.workers.values() {
            let _ = handle.commands.send(ProviderCommand::Shutdown);
        }
        for (_, mut handle) in self.workers.drain() {
            if let Some(thread) = handle.thread.take() {
                let _ = thread.join();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{
        sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
        },
        time::{Duration, UNIX_EPOCH},
    };

    use crate::core::{
        battery::Confidence,
        device::{DeviceCategory, Transport},
        identity::{EndpointKey, HardwareKey},
    };

    use super::*;

    struct FakeProvider {
        id: ProviderId,
        capabilities: Capabilities,
        endpoint: EndpointSnapshot,
        refreshes: Arc<AtomicUsize>,
        diagnostic: bool,
    }

    impl ProviderWorker for FakeProvider {
        fn id(&self) -> ProviderId {
            self.id.clone()
        }

        fn capabilities(&self) -> Capabilities {
            self.capabilities
        }

        fn run(
            self: Box<Self>,
            commands: Receiver<ProviderCommand>,
            events: Sender<ProviderEvent>,
        ) {
            while let Ok(command) = commands.recv() {
                match command {
                    ProviderCommand::Enumerate => {
                        let _ = events.send(ProviderEvent::EndpointsDiscovered {
                            provider: self.id.clone(),
                            snapshots: vec![self.endpoint.clone()],
                        });
                        let reading = BatteryReading::new(
                            64,
                            Some(false),
                            UNIX_EPOCH,
                            Confidence::High,
                            self.id.clone(),
                        )
                        .expect("reading");
                        let _ = events.send(ProviderEvent::BatteryUpdated {
                            endpoint: self.endpoint.key.clone(),
                            slot: BatterySlot::Main,
                            reading,
                        });
                        if self.diagnostic {
                            let _ = events.send(ProviderEvent::ProviderDiagnostic {
                                provider: self.id.clone(),
                                error: crate::providers::ProviderError::new("test diagnostic"),
                            });
                        }
                    }
                    ProviderCommand::Refresh(_) => {
                        self.refreshes.fetch_add(1, Ordering::SeqCst);
                    }
                    ProviderCommand::Suspend => {}
                    ProviderCommand::SystemResume | ProviderCommand::Shutdown => break,
                }
            }
        }
    }

    fn endpoint() -> EndpointSnapshot {
        let mut snapshot = EndpointSnapshot::new(
            EndpointKey::new("fake", "mouse-1"),
            "Test mouse",
            DeviceCategory::Mouse,
            Transport::Ble,
        );
        snapshot.connection = ConnectionState::Connected;
        snapshot.add_keys([HardwareKey::BluetoothMac("AA:BB".into())]);
        snapshot
    }

    fn manager_with_provider(
        poll_interval: Duration,
        capabilities: Capabilities,
        diagnostic: bool,
    ) -> (ProviderManager, Arc<AtomicUsize>) {
        let refreshes = Arc::new(AtomicUsize::new(0));
        let provider = FakeProvider {
            id: ProviderId::new("fake"),
            capabilities,
            endpoint: endpoint(),
            refreshes: refreshes.clone(),
            diagnostic,
        };

        let mut manager = ProviderManager::new(poll_interval);
        manager
            .register(Box::new(provider))
            .expect("register provider");
        (manager, refreshes)
    }

    fn wait_for_events(manager: &mut ProviderManager) {
        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline {
            if !manager.drain().is_empty() {
                return;
            }
            thread::sleep(Duration::from_millis(5));
        }
        panic!("provider did not publish events in time");
    }

    #[test]
    fn collects_snapshots_and_batteries() {
        let (mut manager, _) = manager_with_provider(
            Duration::from_secs(60),
            Capabilities {
                push_events: false,
                safe_query: true,
                battery_service: false,
            },
            false,
        );

        manager.enumerate();
        wait_for_events(&mut manager);

        let endpoint = endpoint();
        let snapshot = manager.snapshot(&endpoint.key).expect("snapshot");
        assert_eq!(snapshot.name, "Test mouse");
        assert_eq!(
            manager
                .battery(&endpoint.key, BatterySlot::Main)
                .map(BatteryReading::percent),
            Some(64)
        );
        assert_eq!(manager.provider_count(), 1);
    }

    #[test]
    fn schedules_fallback_refresh_for_connected_endpoints() {
        let (mut manager, refreshes) = manager_with_provider(
            Duration::from_millis(5),
            Capabilities {
                push_events: false,
                safe_query: true,
                battery_service: false,
            },
            false,
        );

        manager.enumerate();
        wait_for_events(&mut manager);

        let deadline = Instant::now() + Duration::from_secs(2);
        while refreshes.load(Ordering::SeqCst) == 0 && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(10));
            manager.tick();
        }

        assert!(refreshes.load(Ordering::SeqCst) >= 1);
    }

    #[test]
    fn does_not_poll_push_based_providers() {
        let (mut manager, refreshes) = manager_with_provider(
            Duration::from_millis(5),
            Capabilities {
                push_events: true,
                safe_query: true,
                battery_service: false,
            },
            false,
        );

        manager.enumerate();
        wait_for_events(&mut manager);
        thread::sleep(Duration::from_millis(15));
        manager.tick();

        assert_eq!(refreshes.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn keeps_diagnostics_without_stopping_other_events() {
        let (mut manager, _) =
            manager_with_provider(Duration::from_secs(60), Capabilities::default(), true);

        manager.enumerate();
        wait_for_events(&mut manager);

        assert_eq!(manager.diagnostics().len(), 1);
        assert_eq!(manager.diagnostics()[0].1.message, "test diagnostic");
        assert!(manager.snapshot(&endpoint().key).is_some());
    }

    #[test]
    fn shutdown_stops_workers() {
        let (mut manager, _) =
            manager_with_provider(Duration::from_secs(60), Capabilities::default(), false);
        manager.enumerate();
        wait_for_events(&mut manager);

        drop(manager);
    }
}
