use std::{fs, sync::Arc};

use eframe::egui::{self, Color32, FontData, FontDefinitions, FontFamily};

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
    pub success: Color32,
    pub warning: Color32,
    pub danger: Color32,
    /// Track of the battery meter and icon tiles.
    pub track: Color32,
}

/// Returns the palette for the given theme, system accent and contrast mode.
#[must_use]
pub fn palette(mode: ThemeMode, accent: Color32, high_contrast: bool) -> Palette {
    if high_contrast {
        return high_contrast_palette();
    }
    let accent = readable_accent(mode, accent);
    match mode {
        ThemeMode::Dark => Palette {
            panel: Color32::from_rgb(31, 31, 31),
            card: Color32::from_rgb(43, 43, 43),
            border: Color32::from_rgb(61, 61, 61),
            text: Color32::from_rgb(255, 255, 255),
            muted: Color32::from_rgb(168, 168, 168),
            accent,
            success: Color32::from_rgb(108, 203, 122),
            warning: Color32::from_rgb(240, 180, 90),
            danger: Color32::from_rgb(240, 120, 120),
            track: Color32::from_rgb(62, 62, 62),
        },
        ThemeMode::Light => Palette {
            panel: Color32::from_rgb(243, 243, 243),
            card: Color32::from_rgb(255, 255, 255),
            border: Color32::from_rgb(225, 225, 225),
            text: Color32::from_rgb(27, 27, 27),
            muted: Color32::from_rgb(95, 95, 95),
            accent,
            success: Color32::from_rgb(16, 124, 16),
            warning: Color32::from_rgb(157, 93, 0),
            danger: Color32::from_rgb(196, 43, 28),
            track: Color32::from_rgb(232, 232, 232),
        },
    }
}

/// High contrast palette that ignores the system accent.
#[must_use]
pub const fn high_contrast_palette() -> Palette {
    Palette {
        panel: Color32::BLACK,
        card: Color32::BLACK,
        border: Color32::WHITE,
        text: Color32::WHITE,
        muted: Color32::WHITE,
        accent: Color32::from_rgb(255, 255, 0),
        success: Color32::from_rgb(0, 255, 0),
        warning: Color32::from_rgb(255, 255, 0),
        danger: Color32::from_rgb(255, 80, 80),
        track: Color32::from_rgb(70, 70, 70),
    }
}

/// Keeps the system accent legible on the active background.
#[must_use]
pub fn readable_accent(mode: ThemeMode, accent: Color32) -> Color32 {
    let [red, green, blue, _] = accent.to_array();
    let luminance =
        (0.2126 * f32::from(red) + 0.7152 * f32::from(green) + 0.0722 * f32::from(blue)) / 255.0;
    match mode {
        ThemeMode::Dark if luminance < 0.45 => blend(accent, Color32::WHITE, 0.35),
        ThemeMode::Light if luminance > 0.75 => blend(accent, Color32::BLACK, 0.35),
        _ => accent,
    }
}

fn blend(base: Color32, overlay: Color32, amount: f32) -> Color32 {
    let [br, bg, bb, _] = base.to_array();
    let [or, og, ob, _] = overlay.to_array();
    let mix = |a: u8, b: u8| {
        let value = f32::from(a) * (1.0 - amount) + f32::from(b) * amount;
        u8::try_from(value.round() as i32).unwrap_or(255)
    };
    Color32::from_rgb(mix(br, or), mix(bg, og), mix(bb, ob))
}

/// Applies fonts, visuals and spacing for the active theme.
pub fn apply(context: &egui::Context, mode: ThemeMode, accent: Color32, high_contrast: bool) {
    install_fonts(context);
    let colors = palette(mode, accent, high_contrast);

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
    visuals.widgets.inactive.bg_fill = colors.card;
    visuals.widgets.inactive.bg_stroke = egui::Stroke::new(1.0, colors.border);
    visuals.widgets.hovered.bg_stroke = egui::Stroke::new(1.0, colors.accent);
    visuals.widgets.active.bg_stroke = egui::Stroke::new(1.0, colors.accent);

    context.set_theme(preference);
    context.style_mut_of(theme, |style| {
        style.visuals = visuals;
        style.spacing.item_spacing = egui::vec2(8.0, 8.0);
        style.spacing.button_padding = egui::vec2(12.0, 6.0);
    });
}

/// Loads Segoe UI Variable when Windows provides it, falling back to the
/// default egui font otherwise.
fn install_fonts(context: &egui::Context) {
    const CANDIDATES: &[&str] = &[
        r"C:\Windows\Fonts\SegoeUIVF.ttf",
        r"C:\Windows\Fonts\segoeui.ttf",
    ];

    for path in CANDIDATES {
        let Ok(bytes) = fs::read(path) else {
            continue;
        };
        let mut fonts = FontDefinitions::default();
        fonts
            .font_data
            .insert("segoe-ui".to_owned(), Arc::new(FontData::from_owned(bytes)));
        fonts
            .families
            .entry(FontFamily::Proportional)
            .or_default()
            .insert(0, "segoe-ui".to_owned());
        context.set_fonts(fonts);
        return;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dark_accent_is_lightened_when_too_dark() {
        let accent = readable_accent(ThemeMode::Dark, Color32::from_rgb(0, 40, 80));
        let [red, _, blue, _] = accent.to_array();
        assert!(red > 0 && blue > 80);
    }

    #[test]
    fn light_accent_is_darkened_when_too_bright() {
        let accent = readable_accent(ThemeMode::Light, Color32::from_rgb(250, 250, 250));
        let [red, _, _, _] = accent.to_array();
        assert!(red < 250);
    }

    #[test]
    fn palette_keeps_contrasting_text() {
        let dark = palette(ThemeMode::Dark, Color32::from_rgb(0, 120, 215), false);
        assert_ne!(dark.text, dark.card);
        let light = palette(ThemeMode::Light, Color32::from_rgb(0, 120, 215), false);
        assert_ne!(light.text, light.card);
    }

    #[test]
    fn high_contrast_ignores_the_system_accent() {
        let colors = palette(ThemeMode::Light, Color32::from_rgb(0, 120, 215), true);
        assert_eq!(colors.panel, Color32::BLACK);
        assert_eq!(colors.text, Color32::WHITE);
        assert_eq!(colors.accent, Color32::from_rgb(255, 255, 0));
    }
}
