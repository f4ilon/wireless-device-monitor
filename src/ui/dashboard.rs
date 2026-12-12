use eframe::egui::{self, RichText, Stroke};

use crate::{
    app::state::AppState,
    ui::theme::{Palette, palette},
};

/// Renders the main dashboard.
pub fn show(ui: &mut egui::Ui, state: &AppState) {
    let colors = palette(state.theme);

    egui::Frame::new()
        .fill(colors.panel)
        .inner_margin(24)
        .show(ui, |ui| {
            header(ui, &colors);
            ui.add_space(20.0);
            ui.separator();
            ui.add_space(20.0);

            if state.devices.is_empty() {
                empty_state(ui, &colors);
            }

            footer(ui, &colors);
        });
}

fn header(ui: &mut egui::Ui, colors: &Palette) {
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
                RichText::new("Мониторинг беспроводных устройств Windows")
                    .size(13.0)
                    .color(colors.muted),
            );
        });

        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            badge(ui, "Этап 0 · каркас", colors);
        });
    });
}

fn badge(ui: &mut egui::Ui, text: &str, colors: &Palette) {
    egui::Frame::new()
        .fill(colors.card)
        .stroke(Stroke::new(1.0, colors.border))
        .corner_radius(6)
        .inner_margin(egui::Margin::symmetric(8, 4))
        .show(ui, |ui| {
            ui.label(RichText::new(text).size(11.0).color(colors.accent));
        });
}

fn empty_state(ui: &mut egui::Ui, colors: &Palette) {
    egui::Frame::new()
        .fill(colors.card)
        .stroke(Stroke::new(1.0, colors.border))
        .corner_radius(8)
        .inner_margin(20)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(
                RichText::new("Устройства пока не обнаружены")
                    .size(16.0)
                    .strong()
                    .color(colors.text),
            );
            ui.add_space(6.0);
            ui.label(
                RichText::new(
                    "На этом этапе готов только каркас приложения. Обнаружение Bluetooth, USB HID и 2.4 GHz появится на следующих этапах.",
                )
                .size(13.0)
                .color(colors.muted),
            );
        });
}

fn footer(ui: &mut egui::Ui, colors: &Palette) {
    ui.with_layout(egui::Layout::bottom_up(egui::Align::LEFT), |ui| {
        ui.add_space(12.0);
        ui.label(
            RichText::new(concat!(
                "WDM ",
                env!("CARGO_PKG_VERSION"),
                " · single instance · Windows only"
            ))
            .size(11.0)
            .color(colors.muted),
        );
        ui.separator();
    });
}
