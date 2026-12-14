use super::super::widgets::styled_secondary_btn;
use super::FiveKdApp;
use crate::model::{
    ACCENT_GREEN, BG_SURFACE, BORDER_HOVER, BORDER_SUBTLE, RADIUS_CARD, STATUS_CANCELED,
    STATUS_FAILED, TEXT_MUTED, TEXT_PRIMARY,
};
use eframe::egui::{self, Color32, FontFamily, RichText, Rounding, Stroke, Vec2};

impl FiveKdApp {
    pub(crate) fn render_terminal_tab(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("Terminal Output")
                    .size(17.0)
                    .strong()
                    .color(TEXT_PRIMARY),
            );
            ui.label(
                RichText::new(self.count_labels.logs_header.as_str())
                    .size(12.0)
                    .family(FontFamily::Monospace)
                    .color(TEXT_MUTED),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let clear_btn = styled_secondary_btn(
                    "Clear Logs",
                    TEXT_PRIMARY,
                    BORDER_HOVER,
                    Vec2::new(88.0, 28.0),
                );
                if ui.add(clear_btn).clicked() {
                    self.terminal_logs.clear();
                }
            });
        });
        ui.add_space(10.0);

        // Virtualized O(1) log rendering: only lays out visible rows
        let row_height = 19.0;
        let total_rows = self.terminal_logs.len();
        egui::Frame::none()
            .fill(BG_SURFACE)
            .rounding(Rounding::same(RADIUS_CARD))
            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
            .inner_margin(egui::Margin::same(12.0))
            .show(ui, |ui| {
                ui.set_min_size(ui.available_size());
                egui::ScrollArea::vertical()
                    .id_salt("terminal_scroll")
                    .auto_shrink([false, false])
                    .stick_to_bottom(true)
                    .show_rows(ui, row_height, total_rows, |ui, row_range| {
                        for idx in row_range {
                            if let Some(line) = self.terminal_logs.get(idx) {
                                let line_color = if line.contains("[error]")
                                    || line.contains("[extractor error]")
                                    || line.contains("[updater error]")
                                    || line.contains("[config error]")
                                    || line.contains("[deps error]")
                                    || line.contains("[session error]")
                                    || line.contains("[channels error]")
                                    || line.contains("[slice error]")
                                {
                                    STATUS_FAILED
                                } else if line.contains("[cancel]") || line.contains("[pause]") {
                                    STATUS_CANCELED
                                } else if line.starts_with(">>>")
                                    || line.contains("Extracted '")
                                    || line.contains("[resume]")
                                    || line.contains("[updater] Update available:")
                                {
                                    ACCENT_GREEN
                                } else {
                                    Color32::from_rgb(198, 204, 212)
                                };
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(line)
                                            .size(12.0)
                                            .family(FontFamily::Monospace)
                                            .color(line_color),
                                    )
                                    .truncate(),
                                );
                            }
                        }
                    });
            });
    }
}
