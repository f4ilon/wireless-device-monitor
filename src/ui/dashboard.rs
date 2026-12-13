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
            } else {
                let height = (ui.available_height() - 48.0).max(120.0);
                egui::ScrollArea::vertical()
                    .max_height(height)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        for device in &state.devices {
                            crate::ui::device_card::show(ui, device, &colors);
                            ui.add_space(8.0);
                        }
                    });
            }

            footer(ui, &colors, state.devices.len());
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
            badge(ui, "Этап 2 · обнаружение", colors);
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
                    "Подключите USB-приёмник, HID-устройство или Bluetooth-периферию. Устройства без данных о заряде всё равно появятся в списке.",
                )
                .size(13.0)
                .color(colors.muted),
            );
        });
}

fn footer(ui: &mut egui::Ui, colors: &Palette, device_count: usize) {
    ui.with_layout(egui::Layout::bottom_up(egui::Align::LEFT), |ui| {
        ui.add_space(12.0);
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
