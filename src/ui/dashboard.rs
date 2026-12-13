use std::collections::HashMap;

use eframe::egui::{self, RichText, Stroke};

use crate::{
    app::state::{AppState, DeviceFilter},
    core::device::{Device, DeviceCategory, DeviceId},
    ui::{
        device_card::{self, CardAction},
        theme::{Palette, palette},
    },
};

/// Requested navigation or card action.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UiAction {
    OpenSettings,
    Card(DeviceId, CardAction),
}

/// Renders the main dashboard and returns the actions the user requested.
pub fn show(ui: &mut egui::Ui, state: &mut AppState) -> Vec<UiAction> {
    let colors = palette(state.theme, state.accent, state.high_contrast);
    let width = ui.available_width();
    let mut actions = Vec::new();

    egui::Frame::new()
        .fill(colors.panel)
        .inner_margin(20)
        .show(ui, |ui| {
            ui.set_width((width - 40.0).max(200.0));
            header(ui, state, &colors, &mut actions);
            ui.add_space(14.0);
            filters(ui, state, &colors);
            ui.add_space(12.0);
            ui.separator();
            ui.add_space(12.0);

            let visible = state.visible_devices();
            if visible.is_empty() {
                empty_state(ui, state.devices.is_empty(), &colors);
            } else {
                let receivers: HashMap<&DeviceId, &Device> = state
                    .devices
                    .iter()
                    .filter(|device| device.category == DeviceCategory::Receiver)
                    .map(|device| (&device.id, device))
                    .collect();
                let height = (ui.available_height() - 56.0).max(120.0);
                let width = ui.available_width();
                egui::ScrollArea::vertical()
                    .max_height(height)
                    .max_width(width)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        for device in visible {
                            let receiver = device
                                .parent_receiver
                                .as_ref()
                                .and_then(|id| receivers.get(id).copied());
                            if let Some(action) = device_card::show(
                                ui,
                                device,
                                receiver,
                                state.low_battery_threshold,
                                &colors,
                            ) {
                                actions.push(UiAction::Card(device.id.clone(), action));
                            }
                            ui.add_space(8.0);
                        }
                    });
            }

            footer(ui, &colors, state.devices.len());
        });

    actions
}

fn header(ui: &mut egui::Ui, state: &AppState, colors: &Palette, actions: &mut Vec<UiAction>) {
    let summary = state.summary();
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.label(
                RichText::new("Wireless Device Monitor")
                    .size(24.0)
                    .strong()
                    .color(colors.text),
            );
            ui.add_space(2.0);
            ui.label(
                RichText::new(format!(
                    "{} подключено · {} спит · {} без данных",
                    summary.connected, summary.sleeping, summary.no_data
                ))
                .size(12.0)
                .color(colors.muted),
            );
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.button("Настройки").clicked() {
                actions.push(UiAction::OpenSettings);
            }
        });
    });
}

fn filters(ui: &mut egui::Ui, state: &mut AppState, colors: &Palette) {
    let summary = state.summary();
    ui.horizontal_wrapped(|ui| {
        for (filter, label) in [
            (DeviceFilter::All, format!("Все {}", summary.total)),
            (
                DeviceFilter::Connected,
                format!("Подключены {}", summary.connected),
            ),
            (DeviceFilter::Sleeping, format!("Спят {}", summary.sleeping)),
            (
                DeviceFilter::NoData,
                format!("Без данных {}", summary.no_data),
            ),
        ] {
            if chip(ui, state.filter == filter, &label, colors).clicked() {
                state.filter = filter;
            }
        }

        if chip(ui, state.show_receivers, "Приёмники", colors)
            .on_hover_text("Показывать сами USB-приёмники, даже когда их устройства уже в списке")
            .clicked()
        {
            state.show_receivers = !state.show_receivers;
        }
    });
}

fn chip(ui: &mut egui::Ui, selected: bool, label: &str, colors: &Palette) -> egui::Response {
    let text = RichText::new(label).size(12.0).color(if selected {
        colors.accent
    } else {
        colors.muted
    });
    let fill = if selected {
        colors.accent.gamma_multiply(0.16)
    } else {
        colors.card
    };
    let stroke = Stroke::new(
        1.0,
        if selected {
            colors.accent.gamma_multiply(0.6)
        } else {
            colors.border
        },
    );
    ui.add(
        egui::Button::new(text)
            .fill(fill)
            .stroke(stroke)
            .corner_radius(14)
            .min_size(egui::vec2(0.0, 26.0)),
    )
}

fn empty_state(ui: &mut egui::Ui, no_devices: bool, colors: &Palette) {
    egui::Frame::new()
        .fill(colors.card)
        .stroke(Stroke::new(1.0, colors.border))
        .corner_radius(8)
        .inner_margin(20)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            let (title, body) = if no_devices {
                (
                    "Устройства пока не обнаружены",
                    "Подключите USB-приёмник, HID-устройство или Bluetooth-периферию. Устройства без данных о заряде всё равно появятся в списке.",
                )
            } else {
                (
                    "Нет устройств по выбранному фильтру",
                    "Сбросьте фильтр или включите показ приёмников, чтобы увидеть остальные устройства.",
                )
            };
            ui.label(RichText::new(title).size(16.0).strong().color(colors.text));
            ui.add_space(6.0);
            ui.label(RichText::new(body).size(13.0).color(colors.muted));
        });
}

fn footer(ui: &mut egui::Ui, colors: &Palette, device_count: usize) {
    ui.with_layout(egui::Layout::bottom_up(egui::Align::LEFT), |ui| {
        ui.add_space(10.0);
        ui.label(
            RichText::new(format!(
                "WDM {} · устройств: {} · single instance · Windows only",
                env!("CARGO_PKG_VERSION"),
                device_count
            ))
            .size(11.0)
            .color(colors.muted),
        );
        ui.separator();
    });
}
