use std::time::SystemTime;

use eframe::egui::{self, Color32, RichText, Stroke};

use crate::{
    core::{
        battery::{BatteryReading, BatterySlot, BatteryState},
        connection::ConnectionState,
        device::{Device, DeviceCategory, Transport},
    },
    ui::theme::Palette,
};

/// Renders one device card.
pub fn show(ui: &mut egui::Ui, device: &Device, colors: &Palette) {
    egui::Frame::new()
        .fill(colors.card)
        .stroke(Stroke::new(1.0, colors.border))
        .corner_radius(8)
        .inner_margin(16)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.label(
                        RichText::new(device.display_name())
                            .size(16.0)
                            .strong()
                            .color(colors.text),
                    );
                    ui.add_space(2.0);
                    ui.label(
                        RichText::new(subtitle(device))
                            .size(12.0)
                            .color(colors.muted),
                    );
                });

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    battery_summary(ui, device, colors);
                });
            });

            if let BatteryState::Known {
                primary,
                slots,
                is_stale,
            } = &device.battery
            {
                let details = battery_details(primary, slots, *is_stale);
                if !details.is_empty() {
                    ui.add_space(4.0);
                    ui.label(RichText::new(details).size(12.0).color(colors.muted));
                }
            }

            ui.add_space(8.0);
            ui.horizontal(|ui| {
                let (label, color) = connection_style(device.connection, colors);
                badge(ui, label, color);
                ui.label(
                    RichText::new(last_seen(device.last_seen))
                        .size(11.0)
                        .color(colors.muted),
                );
            });
        });
}

fn battery_summary(ui: &mut egui::Ui, device: &Device, colors: &Palette) {
    match &device.battery {
        BatteryState::Known {
            primary, is_stale, ..
        } => {
            let color = battery_color(primary.percent(), *is_stale, colors);
            ui.label(
                RichText::new(format!("{}%", primary.percent()))
                    .size(26.0)
                    .strong()
                    .color(color),
            );
        }
        BatteryState::Unsupported => {
            ui.label(
                RichText::new("Нет данных о заряде")
                    .size(12.0)
                    .color(colors.muted),
            );
        }
        BatteryState::Unknown => {
            ui.label(RichText::new("—").size(26.0).color(colors.muted));
        }
    }
}

fn battery_color(percent: u8, is_stale: bool, colors: &Palette) -> Color32 {
    if is_stale {
        return colors.muted;
    }
    if percent <= 20 {
        Color32::from_rgb(220, 80, 80)
    } else if percent <= 40 {
        Color32::from_rgb(230, 170, 70)
    } else {
        Color32::from_rgb(90, 190, 110)
    }
}

fn battery_details(
    primary: &BatteryReading,
    slots: &std::collections::BTreeMap<BatterySlot, BatteryReading>,
    is_stale: bool,
) -> String {
    let mut details = Vec::new();
    if primary.charging() == Some(true) {
        details.push("зарядка".to_owned());
    }
    if is_stale {
        details.push("данные устарели".to_owned());
    }
    for (slot, reading) in slots {
        if *slot == BatterySlot::Main {
            continue;
        }
        details.push(format!("{} {}%", slot_label(*slot), reading.percent()));
    }
    details.join(" · ")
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

fn badge(ui: &mut egui::Ui, text: &str, color: Color32) {
    egui::Frame::new()
        .fill(color.gamma_multiply(0.18))
        .stroke(Stroke::new(1.0, color.gamma_multiply(0.6)))
        .corner_radius(6)
        .inner_margin(egui::Margin::symmetric(8, 3))
        .show(ui, |ui| {
            ui.label(RichText::new(text).size(11.0).color(color));
        });
}

fn connection_style(state: ConnectionState, colors: &Palette) -> (&'static str, Color32) {
    match state {
        ConnectionState::Connected => ("Подключено", Color32::from_rgb(90, 190, 110)),
        ConnectionState::Sleeping => ("Спит", Color32::from_rgb(230, 170, 70)),
        ConnectionState::Paired => ("Сопряжено", colors.accent),
        ConnectionState::Disconnected => ("Отключено", Color32::from_rgb(200, 100, 100)),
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
}
