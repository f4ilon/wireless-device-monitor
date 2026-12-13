use std::{path::PathBuf, time::Duration};

use eframe::egui;
use tracing::warn;
use windows::Win32::Foundation::HWND;

use crate::{
    app::state::{AppState, Page},
    config::{self, Config, ThemePreference},
    core::{
        device::{Device, DeviceId, Transport},
        discovery::{AliasResponse, DiscoveryHandle},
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
    merge: Option<DeviceId>,
    unmerge: Option<DeviceId>,
    aliases: Option<AliasResponse>,
    window: Option<HWND>,
}

impl WdmApp {
    #[must_use]
    pub fn new(
        config: Config,
        config_path: PathBuf,
        theme: ThemeMode,
        accent: egui::Color32,
        high_contrast: bool,
        devices: Vec<Device>,
        discovery: DiscoveryHandle,
    ) -> Self {
        Self {
            state: AppState::new(
                theme,
                config.theme,
                accent,
                high_contrast,
                config.low_battery_threshold,
                devices,
            ),
            discovery,
            config,
            config_path,
            rename: None,
            merge: None,
            unmerge: None,
            aliases: None,
            window: None,
        }
    }

    fn apply_preferences(&mut self, context: &egui::Context) {
        let theme = match self.state.theme_preference {
            ThemePreference::System => platform::system_theme(),
            ThemePreference::Light => ThemeMode::Light,
            ThemePreference::Dark => ThemeMode::Dark,
        };
        self.state.theme = theme;
        crate::ui::theme::apply(context, theme, self.state.accent, self.state.high_contrast);
        self.apply_title_bar();

        self.config.theme = self.state.theme_preference;
        self.config.low_battery_threshold = self.state.low_battery_threshold;
        if let Err(error) = config::save(&self.config_path, &self.config) {
            warn!(%error, "failed to save settings");
        }
    }

    fn apply_title_bar(&mut self) {
        if self.window.is_none() {
            self.window = platform::find_window(crate::APP_NAME);
        }
        if let Some(window) = self.window {
            let dark = self.state.theme == ThemeMode::Dark;
            let _ = platform::set_dark_title_bar(window, dark);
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
                UiAction::Card(device_id, CardAction::Merge) => {
                    self.merge = Some(device_id);
                }
                UiAction::Card(device_id, CardAction::Unmerge) => {
                    self.aliases = None;
                    self.unmerge = Some(device_id.clone());
                    if let Err(error) = self.discovery.request_aliases(&device_id) {
                        warn!(%error, "failed to request device aliases");
                    }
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

    fn merge_dialog(&mut self, context: &egui::Context) {
        let Some(from) = self.merge.clone() else {
            return;
        };
        let source = self
            .state
            .devices
            .iter()
            .find(|device| device.id == from)
            .map(|device| device.display_name().to_owned())
            .unwrap_or_default();
        let mut close = false;
        let mut target = None;

        egui::Window::new("Объединить устройство")
            .collapsible(false)
            .resizable(false)
            .show(context, |ui| {
                ui.label(format!(
                    "«{source}» будет объединено с выбранным устройством."
                ));
                ui.add_space(4.0);
                egui::ScrollArea::vertical()
                    .max_height(260.0)
                    .show(ui, |ui| {
                        for device in &self.state.devices {
                            if device.id == from {
                                continue;
                            }
                            ui.horizontal(|ui| {
                                ui.add(egui::Label::new(device.display_name()).truncate());
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if ui.small_button("Объединить").clicked() {
                                            target = Some(device.id.clone());
                                        }
                                    },
                                );
                            });
                        }
                    });
                ui.add_space(4.0);
                if ui.button("Отмена").clicked() {
                    close = true;
                }
            });

        if let Some(into) = target {
            if let Err(error) = self.discovery.merge(&from, &into) {
                warn!(%error, "failed to merge devices");
            }
            close = true;
        }
        if close {
            self.merge = None;
        }
    }

    fn unmerge_dialog(&mut self, context: &egui::Context) {
        let Some(device_id) = self.unmerge.clone() else {
            return;
        };
        let mut close = false;
        let mut chosen = None;
        let aliases = self
            .aliases
            .as_ref()
            .filter(|response| response.device_id == device_id);

        egui::Window::new("Разделить устройство")
            .collapsible(false)
            .resizable(false)
            .show(context, |ui| {
                match aliases {
                    None => {
                        ui.label("Загрузка аппаратных ключей…");
                    }
                    Some(response) if response.aliases.is_empty() => {
                        ui.label("У устройства нет аппаратных ключей.");
                    }
                    Some(response) => {
                        ui.label(
                            "Отделённый ключ станет отдельным устройством и получит собственную карточку.",
                        );
                        ui.add_space(4.0);
                        egui::ScrollArea::vertical()
                            .max_height(260.0)
                            .show(ui, |ui| {
                                for alias in &response.aliases {
                                    ui.horizontal(|ui| {
                                        let text_width = (ui.available_width() - 92.0).max(80.0);
                                        ui.allocate_ui_with_layout(
                                            egui::vec2(text_width, 0.0),
                                            egui::Layout::top_down(egui::Align::LEFT),
                                            |ui| {
                                                ui.add(
                                                    egui::Label::new(
                                                        egui::RichText::new(format!(
                                                            "{} · {} · {}",
                                                            alias.key_type,
                                                            short_value(&alias.key_value),
                                                            transport_label(alias.transport)
                                                        ))
                                                        .size(12.0),
                                                    )
                                                    .truncate(),
                                                );
                                            },
                                        );
                                        ui.allocate_ui_with_layout(
                                            egui::vec2(84.0, 0.0),
                                            egui::Layout::top_down(egui::Align::Max),
                                            |ui| {
                                                if ui.small_button("Отделить").clicked() {
                                                    chosen = Some(alias.id);
                                                }
                                            },
                                        );
                                    });
                                }
                            });
                    }
                }
                ui.add_space(4.0);
                if ui.button("Закрыть").clicked() {
                    close = true;
                }
            });

        if let Some(alias_id) = chosen {
            if let Err(error) = self.discovery.unmerge(alias_id) {
                warn!(%error, "failed to unmerge alias");
            }
            close = true;
        }
        if close {
            self.unmerge = None;
            self.aliases = None;
        }
    }
}

fn short_value(value: &str) -> String {
    const LIMIT: usize = 48;
    if value.chars().count() <= LIMIT {
        value.to_owned()
    } else {
        let mut shortened: String = value.chars().take(LIMIT).collect();
        shortened.push('…');
        shortened
    }
}

fn transport_label(transport: Transport) -> &'static str {
    crate::ui::device_card::transport_label(transport)
}

impl eframe::App for WdmApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        while let Some(snapshot) = self.discovery.try_recv() {
            self.state.devices = (*snapshot).clone();
        }
        while let Some(response) = self.discovery.try_recv_aliases() {
            if self.unmerge.as_ref() == Some(&response.device_id) {
                self.aliases = Some(response);
            }
        }
        if self.window.is_none() {
            self.apply_title_bar();
        }

        ui.ctx().request_repaint_after(Duration::from_millis(250));

        if ui.input(|input| input.key_pressed(egui::Key::Escape)) {
            if self.rename.is_some() {
                self.rename = None;
            } else if self.merge.is_some() {
                self.merge = None;
            } else if self.unmerge.is_some() {
                self.unmerge = None;
                self.aliases = None;
            } else if self.state.page == Page::Settings {
                self.state.page = Page::Dashboard;
            }
        }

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
        self.merge_dialog(ui.ctx());
        self.unmerge_dialog(ui.ctx());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_alias_values_are_shortened() {
        assert_eq!(short_value("short"), "short");
        let long = "a".repeat(80);
        let shortened = short_value(&long);
        assert_eq!(shortened.chars().count(), 49);
        assert!(shortened.ends_with('…'));
    }
}
