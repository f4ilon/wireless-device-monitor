use std::{path::PathBuf, time::Duration};

use eframe::egui;
use tracing::warn;

use crate::{
    app::state::{AppState, Page},
    config::{self, Config, ThemePreference},
    core::{
        device::{Device, DeviceId},
        discovery::DiscoveryHandle,
    },
    platform::{self, ThemeMode},
    ui::{dashboard::UiAction, device_card::CardAction},
};

pub mod state;

/// Inline rename dialog state.
struct RenameDialog {
    device_id: DeviceId,
    name: String,
    focus: bool,
}

/// Root application state holder.
pub struct WdmApp {
    state: AppState,
    discovery: DiscoveryHandle,
    config: Config,
    config_path: PathBuf,
    rename: Option<RenameDialog>,
}

impl WdmApp {
    #[must_use]
    pub fn new(
        config: Config,
        config_path: PathBuf,
        theme: ThemeMode,
        accent: egui::Color32,
        devices: Vec<Device>,
        discovery: DiscoveryHandle,
    ) -> Self {
        Self {
            state: AppState::new(
                theme,
                config.theme,
                accent,
                config.low_battery_threshold,
                devices,
            ),
            discovery,
            config,
            config_path,
            rename: None,
        }
    }

    fn apply_preferences(&mut self, context: &egui::Context) {
        let theme = match self.state.theme_preference {
            ThemePreference::System => platform::system_theme(),
            ThemePreference::Light => ThemeMode::Light,
            ThemePreference::Dark => ThemeMode::Dark,
        };
        self.state.theme = theme;
        crate::ui::theme::apply(context, theme, self.state.accent);

        self.config.theme = self.state.theme_preference;
        self.config.low_battery_threshold = self.state.low_battery_threshold;
        if let Err(error) = config::save(&self.config_path, &self.config) {
            warn!(%error, "failed to save settings");
        }
    }

    fn set_hidden(&mut self, device_id: &DeviceId, hidden: bool) {
        if let Some(device) = self
            .state
            .devices
            .iter_mut()
            .find(|device| &device.id == device_id)
        {
            device.is_hidden = hidden;
        }
        if let Err(error) = self.discovery.set_hidden(device_id, hidden) {
            warn!(%error, "failed to update device visibility");
        }
    }

    fn handle_actions(&mut self, actions: Vec<UiAction>) {
        for action in actions {
            match action {
                UiAction::OpenSettings => self.state.page = Page::Settings,
                UiAction::Card(device_id, CardAction::Rename) => {
                    let name = self
                        .state
                        .devices
                        .iter()
                        .find(|device| device.id == device_id)
                        .map(|device| device.display_name().to_owned())
                        .unwrap_or_default();
                    self.rename = Some(RenameDialog {
                        device_id,
                        name,
                        focus: true,
                    });
                }
                UiAction::Card(device_id, CardAction::SetHidden(hidden)) => {
                    self.set_hidden(&device_id, hidden);
                }
            }
        }
    }

    fn rename_dialog(&mut self, context: &egui::Context) {
        let Some(mut dialog) = self.rename.take() else {
            return;
        };
        let mut keep = true;
        let mut apply = false;

        egui::Window::new("Переименовать устройство")
            .collapsible(false)
            .resizable(false)
            .show(context, |ui| {
                ui.label("Имя устройства");
                let response = ui.add(
                    egui::TextEdit::singleline(&mut dialog.name)
                        .hint_text("Системное имя")
                        .desired_width(280.0),
                );
                if dialog.focus {
                    response.request_focus();
                    dialog.focus = false;
                }
                if response.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter)) {
                    apply = true;
                }
                ui.horizontal(|ui| {
                    if ui.button("Сохранить").clicked() {
                        apply = true;
                    }
                    if ui.button("Отмена").clicked() {
                        keep = false;
                    }
                });
                ui.label(
                    egui::RichText::new("Пустое имя вернёт системное название.")
                        .size(11.0)
                        .color(ui.visuals().weak_text_color()),
                );
            });

        if apply {
            let trimmed = dialog.name.trim();
            let name = (!trimmed.is_empty()).then_some(trimmed);
            if let Some(device) = self
                .state
                .devices
                .iter_mut()
                .find(|device| device.id == dialog.device_id)
            {
                device.custom_name = name.map(str::to_owned);
            }
            if let Err(error) = self.discovery.rename(&dialog.device_id, name) {
                warn!(%error, "failed to rename device");
            }
            keep = false;
        }

        if keep {
            self.rename = Some(dialog);
        }
    }
}

impl eframe::App for WdmApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        while let Some(snapshot) = self.discovery.try_recv() {
            self.state.devices = (*snapshot).clone();
        }

        ui.ctx().request_repaint_after(Duration::from_millis(250));

        let mut actions = Vec::new();
        egui::CentralPanel::default().show(ui, |ui| match self.state.page {
            Page::Dashboard => {
                actions = crate::ui::dashboard::show(ui, &mut self.state);
            }
            Page::Settings => {
                let outcome = crate::ui::settings::show(ui, &mut self.state);
                if outcome.back {
                    self.state.page = Page::Dashboard;
                }
                if outcome.changed {
                    self.apply_preferences(ui.ctx());
                }
                for device_id in outcome.unhide {
                    self.set_hidden(&device_id, false);
                }
            }
        });

        self.handle_actions(actions);
        self.rename_dialog(ui.ctx());
    }
}
