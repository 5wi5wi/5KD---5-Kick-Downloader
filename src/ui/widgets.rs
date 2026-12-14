use eframe::egui::{self, Color32, FontFamily, Pos2, Rect, RichText, Rounding, Sense, Shape, Stroke, Vec2};
use std::sync::Arc;

use crate::model::{
    Tab, ACCENT_GREEN, BG_ELEVATED, BG_SURFACE, BORDER_SUBTLE, RADIUS_CONTROL, RADIUS_TRACK,
    TEXT_PRIMARY,
};

// Shared geometric "5" polyline used for both the in-app brand mark and OS window/taskbar icon
pub const BRAND_5_PTS: [(f32, f32); 8] = [
    (0.69, 0.27),
    (0.34, 0.27),
    (0.34, 0.49),
    (0.61, 0.49),
    (0.69, 0.56),
    (0.69, 0.68),
    (0.61, 0.74),
    (0.33, 0.74),
];

/// Lightweight geometric vector brand mark (5 primitives total instead of 288 pixel quads).
pub fn draw_brand_mark(ui: &mut egui::Ui, size: f32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, Rounding::same(RADIUS_CONTROL), BG_SURFACE);
    painter.rect_stroke(rect, Rounding::same(RADIUS_CONTROL), Stroke::new(1.25_f32, ACCENT_GREEN));

    let s = rect.width();
    let ox = rect.min.x;
    let oy = rect.min.y;
    let stroke = Stroke::new((s * 0.105).max(2.0), ACCENT_GREEN);

    let pts: Vec<Pos2> = BRAND_5_PTS
        .iter()
        .map(|&(nx, ny)| Pos2::new(ox + s * nx, oy + s * ny))
        .collect();
    painter.add(Shape::line(pts, stroke));
}

/// Lightweight modern geometric vector icons for sidebar navigation (2–4 primitives each).
pub fn draw_nav_icon(ui: &mut egui::Ui, tab: Tab, size: f32, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    let painter = ui.painter();
    let s = rect.width();
    let ox = rect.min.x;
    let oy = rect.min.y;
    let stroke = Stroke::new(1.6_f32, color);

    match tab {
        Tab::Downloads => {
            painter.line_segment(
                [
                    Pos2::new(ox + s * 0.50, oy + s * 0.16),
                    Pos2::new(ox + s * 0.50, oy + s * 0.62),
                ],
                stroke,
            );
            painter.add(Shape::line(
                vec![
                    Pos2::new(ox + s * 0.31, oy + s * 0.44),
                    Pos2::new(ox + s * 0.50, oy + s * 0.64),
                    Pos2::new(ox + s * 0.69, oy + s * 0.44),
                ],
                stroke,
            ));
            painter.add(Shape::line(
                vec![
                    Pos2::new(ox + s * 0.18, oy + s * 0.68),
                    Pos2::new(ox + s * 0.18, oy + s * 0.84),
                    Pos2::new(ox + s * 0.82, oy + s * 0.84),
                    Pos2::new(ox + s * 0.82, oy + s * 0.68),
                ],
                stroke,
            ));
        }
        Tab::Channels => {
            let center = rect.center();
            painter.circle_stroke(center, s * 0.38, stroke);
            painter.add(Shape::line(
                vec![
                    Pos2::new(ox + s * 0.50, oy + s * 0.12),
                    Pos2::new(ox + s * 0.50, oy + s * 0.50),
                ],
                stroke,
            ));
            painter.add(Shape::line(
                vec![
                    Pos2::new(ox + s * 0.26, oy + s * 0.70),
                    Pos2::new(ox + s * 0.50, oy + s * 0.50),
                    Pos2::new(ox + s * 0.74, oy + s * 0.70),
                ],
                stroke,
            ));
        }
        Tab::Terminal => {
            let box_rect = Rect::from_min_max(
                Pos2::new(ox + s * 0.12, oy + s * 0.18),
                Pos2::new(ox + s * 0.88, oy + s * 0.82),
            );
            painter.rect_stroke(box_rect, Rounding::same(3.0), stroke);
            painter.add(Shape::line(
                vec![
                    Pos2::new(ox + s * 0.28, oy + s * 0.38),
                    Pos2::new(ox + s * 0.44, oy + s * 0.50),
                    Pos2::new(ox + s * 0.28, oy + s * 0.62),
                ],
                stroke,
            ));
            painter.line_segment(
                [
                    Pos2::new(ox + s * 0.52, oy + s * 0.62),
                    Pos2::new(ox + s * 0.72, oy + s * 0.62),
                ],
                stroke,
            );
        }
        Tab::Completed => {
            let center = rect.center();
            painter.circle_stroke(center, s * 0.38, stroke);
            painter.add(Shape::line(
                vec![
                    Pos2::new(ox + s * 0.33, oy + s * 0.51),
                    Pos2::new(ox + s * 0.45, oy + s * 0.63),
                    Pos2::new(ox + s * 0.69, oy + s * 0.39),
                ],
                stroke,
            ));
        }
        Tab::About => {
            let center = rect.center();
            painter.circle_stroke(center, s * 0.38, stroke);
            painter.circle_filled(Pos2::new(ox + s * 0.50, oy + s * 0.34), s * 0.06, color);
            painter.line_segment(
                [
                    Pos2::new(ox + s * 0.50, oy + s * 0.47),
                    Pos2::new(ox + s * 0.50, oy + s * 0.69),
                ],
                stroke,
            );
        }
    }
}

/// Sleek 8px progress bar inside a single-line horizontal layout (never expands vertically).
pub fn draw_progress_row(ui: &mut egui::Ui, progress: f32) {
    draw_progress_row_colored(ui, progress, ACCENT_GREEN);
}

pub fn draw_progress_row_colored(ui: &mut egui::Ui, progress: f32, fill_color: Color32) {
    let clamped = progress.clamp(0.0, 1.0);
    let pct_val = clamped * 100.0;
    let pct_label = if pct_val >= 99.95 {
        "100%".to_string()
    } else {
        format!("{:>5.1}%", pct_val)
    };
    ui.horizontal(|ui| {
        let pct_label_w = 50.0;
        let track_w = (ui.available_width() - pct_label_w - 10.0).max(40.0);
        let (track_rect, track_resp) =
            ui.allocate_exact_size(Vec2::new(track_w, 8.0), Sense::hover());
        track_resp.widget_info(|| {
            egui::WidgetInfo::labeled(
                egui::WidgetType::ProgressIndicator,
                ui.is_enabled(),
                format!("Download progress {}", pct_label.trim()),
            )
        });
        let painter = ui.painter();
        painter.rect_filled(track_rect, Rounding::same(RADIUS_TRACK), BG_ELEVATED);
        painter.rect_stroke(track_rect, Rounding::same(RADIUS_TRACK), Stroke::new(1.0_f32, BORDER_SUBTLE));

        let fill_w = (track_rect.width() * clamped).max(if clamped > 0.0 { 6.0 } else { 0.0 });
        if fill_w > 0.0 {
            let fill_rect =
                Rect::from_min_size(track_rect.min, Vec2::new(fill_w, track_rect.height()));
            painter.rect_filled(fill_rect, Rounding::same(RADIUS_TRACK), fill_color);
        }

        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(
                RichText::new(pct_label)
                    .size(12.0)
                    .family(FontFamily::Monospace)
                    .strong()
                    .color(TEXT_PRIMARY),
            );
        });
    });
}

pub fn styled_secondary_btn(
    label: &str,
    text_color: Color32,
    border: Color32,
    min_size: Vec2,
) -> egui::Button<'_> {
    egui::Button::new(RichText::new(label).size(12.5).strong().color(text_color))
        .fill(BG_ELEVATED)
        .stroke(Stroke::new(1.0_f32, border))
        .rounding(Rounding::same(RADIUS_CONTROL))
        .min_size(min_size)
}

fn sd_rounded_box(px: f32, py: f32, cx: f32, cy: f32, hx: f32, hy: f32, r: f32) -> f32 {
    let qx = (px - cx).abs() - (hx - r);
    let qy = (py - cy).abs() - (hy - r);
    let outside = qx.max(0.0).hypot(qy.max(0.0));
    let inside = qx.max(qy).min(0.0);
    outside + inside - r
}

fn dist_to_segment(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    let dx = bx - ax;
    let dy = by - ay;
    let len_sq = dx * dx + dy * dy;
    let t = if len_sq > 0.0 {
        (((px - ax) * dx + (py - ay) * dy) / len_sq).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (px - (ax + t * dx)).hypot(py - (ay + t * dy))
}

pub fn load_window_icon() -> Arc<egui::IconData> {
    const SIZE: usize = 128;
    const SAMPLES: usize = 4;
    let size_f = SIZE as f32;
    let border_w = 0.042_f32.max(1.25 / size_f);
    let half_border = border_w * 0.5;
    let margin = 0.015_f32;
    let half_box = 0.5 - margin - half_border;
    let corner_r = (0.21875 - half_border).max(0.02);
    let half_five = (0.105_f32 * 0.5).max(0.85 / size_f);

    let mut rgba = vec![0u8; SIZE * SIZE * 4];
    for y in 0..SIZE {
        for x in 0..SIZE {
            let mut sum_r = 0.0_f32;
            let mut sum_g = 0.0_f32;
            let mut sum_b = 0.0_f32;
            let mut sum_a = 0.0_f32;

            for sy in 0..SAMPLES {
                let v = (y as f32 + (sy as f32 + 0.5) / SAMPLES as f32) / size_f;
                for sx in 0..SAMPLES {
                    let u = (x as f32 + (sx as f32 + 0.5) / SAMPLES as f32) / size_f;
                    let d_box = sd_rounded_box(u, v, 0.5, 0.5, half_box, half_box, corner_r);
                    if d_box > half_border {
                        continue;
                    }

                    let mut d_five = f32::MAX;
                    for pair in BRAND_5_PTS.windows(2) {
                        let d = dist_to_segment(u, v, pair[0].0, pair[0].1, pair[1].0, pair[1].1);
                        if d < d_five {
                            d_five = d;
                        }
                    }

                    let (sr, sg, sb) = if d_box >= -half_border || d_five <= half_five {
                        (0.0_f32, 231.0_f32, 1.0_f32) // #00E701
                    } else {
                        (13.0_f32, 14.0_f32, 16.0_f32) // #0D0E10
                    };

                    sum_r += sr;
                    sum_g += sg;
                    sum_b += sb;
                    sum_a += 1.0;
                }
            }

            if sum_a > 0.0 {
                let idx = (y * SIZE + x) * 4;
                rgba[idx] = (sum_r / sum_a).round().clamp(0.0, 255.0) as u8;
                rgba[idx + 1] = (sum_g / sum_a).round().clamp(0.0, 255.0) as u8;
                rgba[idx + 2] = (sum_b / sum_a).round().clamp(0.0, 255.0) as u8;
                rgba[idx + 3] = ((sum_a / (SAMPLES * SAMPLES) as f32) * 255.0)
                    .round()
                    .clamp(0.0, 255.0) as u8;
            }
        }
    }

    Arc::new(egui::IconData {
        rgba,
        width: SIZE as u32,
        height: SIZE as u32,
    })
}
