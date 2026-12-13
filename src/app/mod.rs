use std::time::Duration;

use eframe::egui;

use crate::{
    core::{device::Device, discovery::DiscoveryHandle},
    platform::ThemeMode,
};

pub mod state;

use state::AppState;

/// Root application state holder.
pub struct WdmApp {
    state: AppState,
    discovery: DiscoveryHandle,
}

impl WdmApp {
    #[must_use]
    pub fn new(
        theme: ThemeMode,
        accent: egui::Color32,
        devices: Vec<Device>,
        discovery: DiscoveryHandle,
    ) -> Self {
        Self {
            state: AppState::new(theme, accent, devices),
            discovery,
        }
    }
}

impl eframe::App for WdmApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        while let Some(snapshot) = self.discovery.try_recv() {
            self.state.devices = (*snapshot).clone();
        }

        ui.ctx().request_repaint_after(Duration::from_millis(250));

        egui::CentralPanel::default().show(ui, |ui| {
            crate::ui::dashboard::show(ui, &mut self.state);
        });
    }
}
