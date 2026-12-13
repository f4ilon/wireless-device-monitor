//! Vector device icons and the battery meter.
//!
//! Icons are drawn with the egui painter instead of font glyphs so they render
//! identically in every theme and do not depend on Segoe Fluent Icons being
//! installed.

use eframe::egui::{
    self, Color32, CornerRadius, Pos2, Rect, Shape, Stroke, StrokeKind, pos2, vec2,
};

use crate::core::device::DeviceCategory;

/// Draws a category icon and reserves its space in the layout.
pub fn show(ui: &mut egui::Ui, category: DeviceCategory, color: Color32, size: f32) {
    let (rect, _) = ui.allocate_exact_size(vec2(size, size), egui::Sense::hover());
    draw(ui.painter(), rect, category, color);
}

/// Draws a category icon inside `rect`.
pub fn draw(painter: &egui::Painter, rect: Rect, category: DeviceCategory, color: Color32) {
    let stroke = Stroke::new(1.5, color);
    let center = rect.center();
    let width = rect.width();
    let height = rect.height();
    let radius = CornerRadius::same(3);

    match category {
        DeviceCategory::Mouse => {
            let body = Rect::from_center_size(
                center + vec2(0.0, height * 0.05),
                vec2(width * 0.44, height * 0.64),
            );
            painter.rect_stroke(body, CornerRadius::same(8), stroke, StrokeKind::Inside);
            painter.line_segment(
                [
                    center + vec2(0.0, -height * 0.27),
                    center + vec2(0.0, -height * 0.02),
                ],
                stroke,
            );
            painter.circle_filled(center + vec2(0.0, -height * 0.16), width * 0.03, color);
        }
        DeviceCategory::Keyboard => {
            let body = Rect::from_center_size(center, vec2(width * 0.8, height * 0.5));
            painter.rect_stroke(body, radius, stroke, StrokeKind::Inside);
            for row in 0..2 {
                for column in 0..3 {
                    let point = pos2(
                        body.left() + width * (0.16 + 0.2 * column as f32),
                        body.top() + height * (0.14 + 0.14 * row as f32),
                    );
                    painter.circle_filled(point, width * 0.025, color);
                }
            }
            painter.line_segment(
                [
                    pos2(body.left() + width * 0.16, body.bottom() - height * 0.08),
                    pos2(body.right() - width * 0.16, body.bottom() - height * 0.08),
                ],
                stroke,
            );
        }
        DeviceCategory::Headset => {
            let arc_center = center + vec2(0.0, height * 0.08);
            let arc_radius = width * 0.3;
            let points: Vec<Pos2> = (0..=12)
                .map(|step| {
                    let angle = std::f32::consts::PI + std::f32::consts::PI * step as f32 / 12.0;
                    arc_center + vec2(angle.cos() * arc_radius, angle.sin() * arc_radius)
                })
                .collect();
            painter.add(Shape::line(points, stroke));
            for side in [-1.0, 1.0] {
                let cup = Rect::from_center_size(
                    arc_center + vec2(side * arc_radius, height * 0.04),
                    vec2(width * 0.14, height * 0.26),
                );
                painter.rect_stroke(cup, CornerRadius::same(4), stroke, StrokeKind::Inside);
            }
            painter.line_segment(
                [
                    center + vec2(width * 0.3, height * 0.14),
                    center + vec2(width * 0.22, height * 0.3),
                ],
                stroke,
            );
        }
        DeviceCategory::Earbuds => {
            for side in [-1.0, 1.0] {
                let bud = center + vec2(side * width * 0.16, -height * 0.12);
                painter.circle_stroke(bud, width * 0.09, stroke);
                painter.line_segment(
                    [
                        bud + vec2(0.0, height * 0.08),
                        bud + vec2(0.0, height * 0.24),
                    ],
                    stroke,
                );
            }
        }
        DeviceCategory::Gamepad => {
            let body = Rect::from_center_size(center, vec2(width * 0.72, height * 0.44));
            painter.rect_stroke(body, CornerRadius::same(10), stroke, StrokeKind::Inside);
            painter.line_segment(
                [
                    center + vec2(-width * 0.2, 0.0),
                    center + vec2(-width * 0.08, 0.0),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    center + vec2(-width * 0.14, -height * 0.07),
                    center + vec2(-width * 0.14, height * 0.07),
                ],
                stroke,
            );
            painter.circle_stroke(
                center + vec2(width * 0.18, -height * 0.05),
                width * 0.035,
                stroke,
            );
            painter.circle_stroke(
                center + vec2(width * 0.26, height * 0.05),
                width * 0.035,
                stroke,
            );
        }
        DeviceCategory::Stylus => {
            painter.line_segment(
                [
                    center + vec2(-width * 0.26, height * 0.26),
                    center + vec2(width * 0.22, -height * 0.22),
                ],
                Stroke::new(2.0, color),
            );
            painter.add(Shape::convex_polygon(
                vec![
                    center + vec2(-width * 0.26, height * 0.26),
                    center + vec2(-width * 0.34, height * 0.34),
                    center + vec2(-width * 0.18, height * 0.3),
                ],
                color,
                Stroke::NONE,
            ));
        }
        DeviceCategory::Speaker => {
            let body = Rect::from_center_size(
                center + vec2(-width * 0.18, 0.0),
                vec2(width * 0.22, height * 0.5),
            );
            painter.rect_stroke(body, radius, stroke, StrokeKind::Inside);
            painter.add(Shape::convex_polygon(
                vec![
                    pos2(body.right(), center.y - height * 0.1),
                    pos2(center.x + width * 0.24, center.y - height * 0.3),
                    pos2(center.x + width * 0.24, center.y + height * 0.3),
                    pos2(body.right(), center.y + height * 0.1),
                ],
                color.gamma_multiply(0.2),
                stroke,
            ));
            for offset in [0.16, 0.26] {
                painter.circle_stroke(
                    center + vec2(width * 0.24, 0.0),
                    width * offset,
                    Stroke::new(1.0, color.gamma_multiply(0.7)),
                );
            }
        }
        DeviceCategory::Receiver => {
            let body = Rect::from_center_size(
                center + vec2(-width * 0.04, height * 0.06),
                vec2(width * 0.5, height * 0.34),
            );
            painter.rect_stroke(body, radius, stroke, StrokeKind::Inside);
            let plug = Rect::from_center_size(
                body.center() + vec2(width * 0.38, 0.0),
                vec2(width * 0.16, height * 0.18),
            );
            painter.rect_stroke(plug, CornerRadius::same(1), stroke, StrokeKind::Inside);
            painter.line_segment(
                [
                    body.center() + vec2(-width * 0.12, 0.0),
                    body.center() + vec2(width * 0.06, 0.0),
                ],
                stroke,
            );
        }
        DeviceCategory::Other => {
            let body = Rect::from_center_size(center, vec2(width * 0.56, height * 0.56));
            painter.rect_stroke(body, CornerRadius::same(8), stroke, StrokeKind::Inside);
            painter.circle_filled(center, width * 0.06, color);
        }
    }
}

/// Draws a battery outline with a proportional fill and an optional bolt.
pub fn battery(
    ui: &mut egui::Ui,
    percent: Option<u8>,
    charging: bool,
    fill: Color32,
    track: Color32,
    border: Color32,
) {
    let (rect, _) = ui.allocate_exact_size(vec2(40.0, 18.0), egui::Sense::hover());
    let painter = ui.painter();
    let body = Rect::from_min_size(rect.min, vec2(rect.width() - 4.0, rect.height()));
    let stroke = Stroke::new(1.2, border);
    painter.rect_stroke(body, CornerRadius::same(3), stroke, StrokeKind::Inside);
    let nub = Rect::from_min_size(
        pos2(body.right() + 1.0, body.center().y - 3.0),
        vec2(3.0, 6.0),
    );
    painter.rect_filled(nub, CornerRadius::same(1), border);

    let inner = body.shrink(2.5);
    painter.rect_filled(inner, CornerRadius::same(2), track);
    if let Some(percent) = percent {
        let width = inner.width() * f32::from(percent.min(100)) / 100.0;
        if width > 0.0 {
            let filled = Rect::from_min_size(inner.min, vec2(width, inner.height()));
            painter.rect_filled(filled, CornerRadius::same(2), fill);
        }
    }

    if charging {
        let center = body.center();
        let bolt = vec![
            center + vec2(1.0, -6.0),
            center + vec2(-3.0, 1.0),
            center + vec2(0.0, 1.0),
            center + vec2(-1.0, 6.0),
            center + vec2(4.0, -1.5),
            center + vec2(1.0, -1.5),
        ];
        painter.add(Shape::convex_polygon(bolt, Color32::BLACK, Stroke::NONE));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_category_has_an_icon() {
        egui::__run_test_ui(|ui| {
            for category in [
                DeviceCategory::Mouse,
                DeviceCategory::Keyboard,
                DeviceCategory::Headset,
                DeviceCategory::Earbuds,
                DeviceCategory::Gamepad,
                DeviceCategory::Stylus,
                DeviceCategory::Speaker,
                DeviceCategory::Receiver,
                DeviceCategory::Other,
            ] {
                show(ui, category, Color32::WHITE, 24.0);
            }
            battery(
                ui,
                Some(42),
                true,
                Color32::GREEN,
                Color32::DARK_GRAY,
                Color32::GRAY,
            );
        });
    }
}
