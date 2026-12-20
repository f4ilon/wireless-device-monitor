use eframe::egui::{self, RichText, Stroke};

use crate::{
    app::state::AppState,
    config::ThemePreference,
    core::device::DeviceId,
    ui::theme::{Palette, palette},
};

/// What the settings page asks the application to do after rendering.
#[derive(Debug, Default)]
pub struct SettingsOutcome {
    /// Return to the dashboard.
    pub back: bool,
    /// Theme or threshold changed and should be persisted.
    pub changed: bool,
    /// Hidden devices the user wants back in the list.
    pub unhide: Vec<DeviceId>,
}

/// Renders the settings page.
pub fn show(ui: &mut egui::Ui, state: &mut AppState) -> SettingsOutcome {
    let colors = palette(state.theme, state.accent, state.high_contrast);
    let width = ui.available_width();
    let mut outcome = SettingsOutcome::default();

    egui::Frame::new()
        .fill(colors.panel)
        .inner_margin(20)
        .show(ui, |ui| {
            ui.set_width((width - 40.0).max(200.0));
            header(ui, &colors, &mut outcome);
            ui.add_space(12.0);

            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    appearance(ui, state, &colors, &mut outcome);
                    ui.add_space(10.0);
                    battery(ui, state, &colors, &mut outcome);
                    ui.add_space(10.0);
                    list_options(ui, state, &colors);
                    ui.add_space(10.0);
                    behavior(ui, state, &colors, &mut outcome);
                    ui.add_space(10.0);
                    hidden_devices(ui, state, &colors, &mut outcome);
                    ui.add_space(10.0);
                    about(ui, &colors);
                });
        });

    outcome
}

fn header(ui: &mut egui::Ui, colors: &Palette, outcome: &mut SettingsOutcome) {
    ui.horizontal(|ui| {
        ui.label(
            RichText::new("Настройки")
                .size(24.0)
                .strong()
                .color(colors.text),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.button("Готово").clicked() {
                outcome.back = true;
            }
        });
    });
}

fn section(ui: &mut egui::Ui, title: &str, colors: &Palette, contents: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::new()
        .fill(colors.card)
        .stroke(Stroke::new(1.0, colors.border))
        .corner_radius(10)
        .inner_margin(14)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(title).size(14.0).strong().color(colors.text));
            ui.add_space(6.0);
            contents(ui);
        });
}

fn appearance(
    ui: &mut egui::Ui,
    state: &mut AppState,
    colors: &Palette,
    outcome: &mut SettingsOutcome,
) {
    section(ui, "Оформление", colors, |ui| {
        ui.horizontal_wrapped(|ui| {
            if ui
                .radio_value(
                    &mut state.theme_preference,
                    ThemePreference::System,
                    "Как в системе",
                )
                .changed()
            {
                outcome.changed = true;
            }
            if ui
                .radio_value(
                    &mut state.theme_preference,
                    ThemePreference::Light,
                    "Светлая",
                )
                .changed()
            {
                outcome.changed = true;
            }
            if ui
                .radio_value(&mut state.theme_preference, ThemePreference::Dark, "Тёмная")
                .changed()
            {
                outcome.changed = true;
            }
        });
        ui.add_space(2.0);
        ui.label(
            RichText::new("Акцентный цвет берётся из параметров Windows.")
                .size(11.0)
                .color(colors.muted),
        );
    });
}

fn battery(
    ui: &mut egui::Ui,
    state: &mut AppState,
    colors: &Palette,
    outcome: &mut SettingsOutcome,
) {
    section(ui, "Заряд", colors, |ui| {
        if ui
            .add(
                egui::Slider::new(&mut state.low_battery_threshold, 5..=50)
                    .text("Порог низкого заряда")
                    .suffix(" %"),
            )
            .changed()
        {
            outcome.changed = true;
        }
        ui.label(
            RichText::new("Ниже порога процент показывается красным.")
                .size(11.0)
                .color(colors.muted),
        );
    });
}

fn list_options(ui: &mut egui::Ui, state: &mut AppState, colors: &Palette) {
    section(ui, "Список устройств", colors, |ui| {
        ui.checkbox(&mut state.show_receivers, "Показывать USB-приёмники");
        ui.checkbox(
            &mut state.show_hidden,
            "Показывать скрытые устройства в списке",
        );
    });
}

fn behavior(
    ui: &mut egui::Ui,
    state: &mut AppState,
    colors: &Palette,
    outcome: &mut SettingsOutcome,
) {
    section(ui, "Поведение", colors, |ui| {
        if ui
            .checkbox(
                &mut state.close_to_tray,
                "Сворачивать в трей при закрытии окна",
            )
            .changed()
        {
            outcome.changed = true;
        }
        if ui
            .checkbox(
                &mut state.start_with_windows,
                "Запускать при входе в Windows",
            )
            .changed()
        {
            outcome.changed = true;
        }
        ui.label(
            RichText::new(
                "Автозапуск добавляет приложение в HKCU\\…\\Run только по вашему согласию.",
            )
            .size(11.0)
            .color(colors.muted),
        );
    });
}

fn hidden_devices(
    ui: &mut egui::Ui,
    state: &AppState,
    colors: &Palette,
    outcome: &mut SettingsOutcome,
) {
    let hidden: Vec<(DeviceId, String)> = state
        .hidden_devices()
        .into_iter()
        .map(|device| (device.id.clone(), device.display_name().to_owned()))
        .collect();

    section(ui, "Скрытые устройства", colors, |ui| {
        if hidden.is_empty() {
            ui.label(
                RichText::new("Скрытых устройств нет. Кнопка «Скрыть» есть на каждой карточке.")
                    .size(12.0)
                    .color(colors.muted),
            );
            return;
        }
        for (device_id, name) in hidden {
            ui.horizontal(|ui| {
                ui.label(RichText::new(name).size(13.0).color(colors.text));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("Показать").clicked() {
                        outcome.unhide.push(device_id.clone());
                    }
                });
            });
        }
    });
}

fn about(ui: &mut egui::Ui, colors: &Palette) {
    section(ui, "О приложении", colors, |ui| {
        ui.label(
            RichText::new(format!(
                "Wireless Device Monitor {} · Windows only · без телеметрии",
                env!("CARGO_PKG_VERSION")
            ))
            .size(12.0)
            .color(colors.muted),
        );
        ui.label(
            RichText::new("Переименование: кнопка «Имя» на карточке устройства.")
                .size(11.0)
                .color(colors.muted),
        );
    });
}
