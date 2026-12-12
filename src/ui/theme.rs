use eframe::egui::{self, Color32};

use crate::platform::ThemeMode;

/// Windows 11-inspired color palette.
#[derive(Debug, Clone, Copy)]
pub struct Palette {
    pub panel: Color32,
    pub card: Color32,
    pub border: Color32,
    pub text: Color32,
    pub muted: Color32,
    pub accent: Color32,
}

/// Returns the palette for the given theme.
#[must_use]
pub const fn palette(mode: ThemeMode) -> Palette {
    match mode {
        ThemeMode::Dark => Palette {
            panel: Color32::from_rgb(31, 31, 31),
            card: Color32::from_rgb(43, 43, 43),
            border: Color32::from_rgb(61, 61, 61),
            text: Color32::from_rgb(255, 255, 255),
            muted: Color32::from_rgb(168, 168, 168),
            accent: Color32::from_rgb(96, 205, 255),
        },
        ThemeMode::Light => Palette {
            panel: Color32::from_rgb(243, 243, 243),
            card: Color32::from_rgb(255, 255, 255),
            border: Color32::from_rgb(225, 225, 225),
            text: Color32::from_rgb(27, 27, 27),
            muted: Color32::from_rgb(95, 95, 95),
            accent: Color32::from_rgb(0, 103, 192),
        },
    }
}

/// Applies the base visuals and spacing for the active theme.
pub fn apply(context: &egui::Context, mode: ThemeMode) {
    let colors = palette(mode);

    let (theme, preference) = match mode {
        ThemeMode::Light => (egui::Theme::Light, egui::ThemePreference::Light),
        ThemeMode::Dark => (egui::Theme::Dark, egui::ThemePreference::Dark),
    };

    let mut visuals = match mode {
        ThemeMode::Light => egui::Visuals::light(),
        ThemeMode::Dark => egui::Visuals::dark(),
    };

    visuals.panel_fill = colors.panel;
    visuals.window_fill = colors.card;
    visuals.extreme_bg_color = colors.card;
    visuals.faint_bg_color = colors.card;
    visuals.override_text_color = Some(colors.text);
    visuals.hyperlink_color = colors.accent;
    visuals.selection.bg_fill = colors.accent.gamma_multiply(0.35);
    visuals.selection.stroke = egui::Stroke::new(1.0, colors.accent);
    visuals.widgets.noninteractive.bg_fill = colors.card;

    context.set_theme(preference);
    context.style_mut_of(theme, |style| {
        style.visuals = visuals;
        style.spacing.item_spacing = egui::vec2(8.0, 8.0);
        style.spacing.button_padding = egui::vec2(12.0, 6.0);
    });
}
