use std::time::SystemTime;

use eframe::egui::{self, Color32, RichText, Stroke};

use crate::{
    core::{
        battery::{BatteryReading, BatterySlot, BatteryState, Confidence},
        connection::ConnectionState,
        device::{Device, DeviceCategory, Transport},
    },
    ui::{icons, theme::Palette},
};

/// User action requested from one device card.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CardAction {
    Rename,
    SetHidden(bool),
    Merge,
    Unmerge,
    ToggleTray,
}

/// Renders one device card and returns the requested action.
pub fn show(
    ui: &mut egui::Ui,
    device: &Device,
    receiver: Option<&Device>,
    threshold: u8,
    colors: &Palette,
) -> Option<CardAction> {
    let mut action = None;
    let frame = egui::Frame::new()
        .fill(colors.card)
        .stroke(Stroke::new(1.0, colors.border))
        .corner_radius(10)
        .inner_margin(14)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                icon_tile(ui, device.category, colors);
                ui.add_space(2.0);
                let text_width = (ui.available_width() - 148.0).max(60.0);
                ui.allocate_ui_with_layout(
                    egui::vec2(text_width, 0.0),
                    egui::Layout::top_down(egui::Align::LEFT),
                    |ui| {
                        ui.add(
                            egui::Label::new(
                                RichText::new(device.display_name())
                                    .size(16.0)
                                    .strong()
                                    .color(colors.text),
                            )
                            .truncate(),
                        );
                        ui.add_space(1.0);
                        ui.add(
                            egui::Label::new(
                                RichText::new(subtitle(device))
                                    .size(12.0)
                                    .color(colors.muted),
                            )
                            .truncate(),
                        );
                    },
                );

                ui.allocate_ui_with_layout(
                    egui::vec2(140.0, 0.0),
                    egui::Layout::top_down(egui::Align::Max),
                    |ui| battery_block(ui, device, threshold, colors),
                );
            });

            if let BatteryState::Known { slots, .. } = &device.battery {
                slot_row(ui, slots, colors);
            }

            ui.add_space(6.0);
            ui.horizontal(|ui| {
                let (label, color) = connection_style(device.connection, colors);
                badge(ui, label, color);
                if let Some(receiver) = receiver {
                    badge(ui, receiver.display_name(), colors.accent);
                }
                ui.label(
                    RichText::new(last_seen(device.last_seen))
                        .size(11.0)
                        .color(colors.muted),
                );
            });
            ui.add_space(2.0);
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if device.is_hidden {
                        if ui.small_button("Показать").clicked() {
                            action = Some(CardAction::SetHidden(false));
                        }
                    } else if ui.small_button("Скрыть").clicked() {
                        action = Some(CardAction::SetHidden(true));
                    }
                    if ui
                        .small_button("Имя")
                        .on_hover_text("Переименовать устройство")
                        .clicked()
                    {
                        action = Some(CardAction::Rename);
                    }
                    if ui
                        .small_button("Слить")
                        .on_hover_text("Объединить с другим устройством")
                        .clicked()
                    {
                        action = Some(CardAction::Merge);
                    }
                    if ui
                        .small_button("Отделить")
                        .on_hover_text("Разделить аппаратные ключи устройства")
                        .clicked()
                    {
                        action = Some(CardAction::Unmerge);
                    }
                    if ui
                        .small_button(if device.is_favorite {
                            "Из трея"
                        } else {
                            "В трей"
                        })
                        .on_hover_text("Показывать заряд устройства отдельной иконкой в трее")
                        .clicked()
                    {
                        action = Some(CardAction::ToggleTray);
                    }
                });
            });
        });

    frame.response.on_hover_text(tooltip(device, receiver));
    action
}

fn icon_tile(ui: &mut egui::Ui, category: DeviceCategory, colors: &Palette) {
    egui::Frame::new()
        .fill(colors.accent.gamma_multiply(0.12))
        .stroke(Stroke::new(1.0, colors.accent.gamma_multiply(0.25)))
        .corner_radius(9)
        .inner_margin(8)
        .show(ui, |ui| {
            icons::show(ui, category, colors.accent, 24.0);
        });
}

fn battery_block(ui: &mut egui::Ui, device: &Device, threshold: u8, colors: &Palette) {
    ui.vertical(|ui| {
        ui.with_layout(
            egui::Layout::right_to_left(egui::Align::Center),
            |ui| match &device.battery {
                BatteryState::Known {
                    primary, is_stale, ..
                } => {
                    let percent = primary.percent();
                    let stale = *is_stale || device.connection == ConnectionState::Disconnected;
                    let color = battery_color(percent, stale, threshold, colors);
                    ui.label(
                        RichText::new(format!("{percent}%"))
                            .size(24.0)
                            .strong()
                            .color(color),
                    );
                    icons::battery(
                        ui,
                        Some(percent),
                        primary.charging() == Some(true),
                        color,
                        colors.track,
                        colors.border,
                    );
                }
                BatteryState::Unsupported => {
                    ui.label(RichText::new("Нет данных").size(13.0).color(colors.muted));
                    icons::battery(ui, None, false, colors.muted, colors.track, colors.border);
                }
                BatteryState::Unknown => {
                    ui.label(RichText::new("—").size(24.0).color(colors.muted));
                    icons::battery(ui, None, false, colors.muted, colors.track, colors.border);
                }
            },
        );

        let note = battery_note(device);
        if !note.is_empty() {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add(
                    egui::Label::new(RichText::new(note).size(11.0).color(colors.muted)).truncate(),
                );
            });
        }
    });
}

fn battery_note(device: &Device) -> String {
    let mut notes = Vec::new();
    match &device.battery {
        BatteryState::Known {
            primary, is_stale, ..
        } => {
            if primary.charging() == Some(true) {
                notes.push("зарядка");
            }
            if device.connection == ConnectionState::Sleeping {
                notes.push("в режиме сна");
            }
            if *is_stale {
                notes.push("последнее значение");
            }
        }
        BatteryState::Unsupported => notes.push("устройство не отдаёт заряд"),
        BatteryState::Unknown => notes.push("ещё не опрашивалось"),
    }
    notes.join(" · ")
}

fn slot_row(
    ui: &mut egui::Ui,
    slots: &std::collections::BTreeMap<BatterySlot, BatteryReading>,
    colors: &Palette,
) {
    if slots.len() <= 1 {
        return;
    }
    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        for (slot, reading) in slots {
            if *slot == BatterySlot::Main {
                continue;
            }
            badge(
                ui,
                &format!("{} {}%", slot_label(*slot), reading.percent()),
                colors.accent,
            );
        }
    });
}

fn battery_color(percent: u8, is_stale: bool, threshold: u8, colors: &Palette) -> Color32 {
    if is_stale {
        return colors.muted;
    }
    if percent <= threshold {
        colors.danger
    } else if percent <= threshold.saturating_add(20) {
        colors.warning
    } else {
        colors.success
    }
}

fn slot_label(slot: BatterySlot) -> &'static str {
    match slot {
        BatterySlot::Main => "основная",
        BatterySlot::Left => "левый",
        BatterySlot::Right => "правый",
        BatterySlot::Case => "кейс",
    }
}

fn subtitle(device: &Device) -> String {
    let mut parts = Vec::new();
    let display_name = device.display_name();
    if let Some(vendor) = &device.vendor
        && vendor != display_name
    {
        parts.push(vendor.clone());
    }
    if let Some(model) = &device.model
        && model != display_name
        && !parts.iter().any(|part| part == model)
    {
        parts.push(model.clone());
    }
    parts.push(category_label(device.category).to_owned());
    parts.push(transport_label(device.active_transport).to_owned());
    parts.join(" · ")
}

fn tooltip(device: &Device, receiver: Option<&Device>) -> String {
    let mut lines = vec![device.display_name().to_owned()];
    let sources: Vec<&str> = device
        .sources
        .iter()
        .map(|source| source.as_str())
        .collect();
    if !sources.is_empty() {
        lines.push(format!("Источник: {}", sources.join(", ")));
    }
    if let BatteryState::Known { primary, .. } = &device.battery {
        lines.push(format!(
            "Уверенность: {}",
            confidence_label(primary.confidence())
        ));
    }
    if let Some(receiver) = receiver {
        lines.push(format!("Приёмник: {}", receiver.display_name()));
    }
    lines.push(last_seen(device.last_seen));
    lines.join("\n")
}

fn confidence_label(confidence: Confidence) -> &'static str {
    match confidence {
        Confidence::High => "высокая",
        Confidence::Medium => "средняя",
        Confidence::Low => "низкая",
    }
}

fn badge(ui: &mut egui::Ui, text: &str, color: Color32) {
    egui::Frame::new()
        .fill(color.gamma_multiply(0.16))
        .stroke(Stroke::new(1.0, color.gamma_multiply(0.5)))
        .corner_radius(6)
        .inner_margin(egui::Margin::symmetric(8, 3))
        .show(ui, |ui| {
            ui.label(RichText::new(text).size(11.0).color(color));
        });
}

fn connection_style(state: ConnectionState, colors: &Palette) -> (&'static str, Color32) {
    match state {
        ConnectionState::Connected => ("Подключено", colors.success),
        ConnectionState::Sleeping => ("Спит", colors.warning),
        ConnectionState::Paired => ("Сопряжено", colors.accent),
        ConnectionState::Disconnected => ("Отключено", colors.danger),
        ConnectionState::Unknown => ("Неизвестно", colors.muted),
    }
}

pub(crate) fn category_label(category: DeviceCategory) -> &'static str {
    match category {
        DeviceCategory::Mouse => "Мышь",
        DeviceCategory::Keyboard => "Клавиатура",
        DeviceCategory::Headset => "Гарнитура",
        DeviceCategory::Earbuds => "Наушники",
        DeviceCategory::Gamepad => "Геймпад",
        DeviceCategory::Stylus => "Стилус",
        DeviceCategory::Speaker => "Динамик",
        DeviceCategory::Receiver => "Приёмник",
        DeviceCategory::Other => "Устройство",
    }
}

pub(crate) fn transport_label(transport: Transport) -> &'static str {
    match transport {
        Transport::BluetoothClassic => "Bluetooth",
        Transport::Ble => "Bluetooth LE",
        Transport::UsbHid => "USB HID",
        Transport::UsbReceiver24Ghz => "USB-приёмник 2.4 ГГц",
        Transport::Wifi => "Wi-Fi",
        Transport::Unknown => "Транспорт неизвестен",
    }
}

fn last_seen(time: SystemTime) -> String {
    match SystemTime::now().duration_since(time) {
        Ok(elapsed) if elapsed.as_secs() < 5 => "только что".to_owned(),
        Ok(elapsed) if elapsed.as_secs() < 120 => {
            format!("обновлено {} с назад", elapsed.as_secs())
        }
        Ok(elapsed) => format!("обновлено {} мин назад", elapsed.as_secs() / 60),
        Err(_) => "только что".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_cover_all_transports() {
        assert_eq!(transport_label(Transport::Ble), "Bluetooth LE");
        assert_eq!(
            transport_label(Transport::UsbReceiver24Ghz),
            "USB-приёмник 2.4 ГГц"
        );
    }

    #[test]
    fn category_labels_are_russian() {
        assert_eq!(category_label(DeviceCategory::Mouse), "Мышь");
        assert_eq!(category_label(DeviceCategory::Receiver), "Приёмник");
    }

    #[test]
    fn confidence_labels_are_readable() {
        assert_eq!(confidence_label(Confidence::High), "высокая");
        assert_eq!(confidence_label(Confidence::Low), "низкая");
    }

    #[test]
    fn low_battery_threshold_drives_the_color() {
        let colors = crate::ui::theme::palette(
            crate::platform::ThemeMode::Dark,
            Color32::from_rgb(0, 120, 215),
            false,
        );
        assert_eq!(battery_color(15, false, 20, &colors), colors.danger);
        assert_eq!(battery_color(25, false, 20, &colors), colors.warning);
        assert_eq!(battery_color(80, false, 20, &colors), colors.success);
        assert_eq!(battery_color(15, true, 20, &colors), colors.muted);
    }
}
