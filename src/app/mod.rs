pub mod state;

use eframe::egui;

use crate::platform::ThemeMode;
use state::AppState;

/// Root application state holder.
pub struct WdmApp {
    state: AppState,
}

impl WdmApp {
    #[must_use]
    pub fn new(theme: ThemeMode) -> Self {
        Self {
            state: AppState::new(theme),
        }
    }
}

impl eframe::App for WdmApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        egui::CentralPanel::default().show(ui, |ui| {
            crate::ui::dashboard::show(ui, &self.state);
        });
    }
}
