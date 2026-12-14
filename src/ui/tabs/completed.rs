use super::super::widgets::styled_secondary_btn;
use super::FiveKdApp;
use crate::model::{
    DownloadItem, DownloadStatus, BG_SURFACE, BORDER_HOVER, BORDER_SUBTLE, RADIUS_CARD, TEXT_MUTED,
    TEXT_PRIMARY,
};
use crate::process::open_output_folder;
use eframe::egui::{self, FontFamily, RichText, Rounding, Stroke, Vec2};

impl FiveKdApp {
    /// Returns `true` when the user asked to retry this failed entry.
    pub(crate) fn render_history_card(&self, ui: &mut egui::Ui, item: &DownloadItem) -> bool {
        let mut retry_clicked = false;
        egui::Frame::none()
            .fill(BG_SURFACE)
            .rounding(Rounding::same(RADIUS_CARD))
            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
            .inner_margin(egui::Margin::symmetric(16.0, 12.0))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.horizontal(|ui| {
                    let show_open_btn =
                        !item.output_path.is_empty() && item.status == DownloadStatus::Completed;
                    let show_retry = item.status == DownloadStatus::Failed;
                    let buttons_w = if show_open_btn { 96.0 } else { 0.0 }
                        + if show_retry { 72.0 } else { 0.0 };
                    let gap_w = if show_open_btn && show_retry {
                        8.0
                    } else {
                        0.0
                    };
                    let actions_w = if buttons_w > 0.0 {
                        buttons_w + gap_w + 12.0
                    } else {
                        0.0
                    };
                    let info_w = (ui.available_width() - actions_w).max(80.0);

                    ui.allocate_ui_with_layout(
                        Vec2::new(info_w, 0.0),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            ui.set_max_width(info_w);
                            ui.add(
                                egui::Label::new(
                                    RichText::new(&item.title)
                                        .size(13.5)
                                        .strong()
                                        .color(TEXT_PRIMARY),
                                )
                                .truncate(),
                            );
                            ui.add_space(3.0);
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing.x = 6.0;
                                ui.label(
                                    RichText::new(item.status.label())
                                        .size(12.0)
                                        .strong()
                                        .color(item.status.color()),
                                );
                                ui.label(RichText::new("·").size(12.0).color(TEXT_MUTED));
                                ui.label(
                                    RichText::new(item.specs.as_str())
                                        .size(11.5)
                                        .family(FontFamily::Monospace)
                                        .color(TEXT_MUTED),
                                );
                                ui.label(RichText::new("·").size(12.0).color(TEXT_MUTED));
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(&item.status_text)
                                            .size(11.5)
                                            .family(FontFamily::Monospace)
                                            .color(TEXT_MUTED),
                                    )
                                    .truncate(),
                                );
                            });
                        },
                    );

                    if show_open_btn || show_retry {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if show_retry {
                                let retry_btn = styled_secondary_btn(
                                    "Retry",
                                    TEXT_PRIMARY,
                                    BORDER_HOVER,
                                    Vec2::new(72.0, 30.0),
                                );
                                if ui.add(retry_btn).clicked() {
                                    retry_clicked = true;
                                }
                            }
                            if show_open_btn {
                                let open_btn = styled_secondary_btn(
                                    "Open Folder",
                                    TEXT_PRIMARY,
                                    BORDER_HOVER,
                                    Vec2::new(96.0, 30.0),
                                );
                                if ui.add(open_btn).clicked() {
                                    open_output_folder(
                                        &item.output_path,
                                        item.saved_file_path.as_deref(),
                                    );
                                }
                            }
                        });
                    }
                });
            });
        retry_clicked
    }

    pub(crate) fn render_completed_tab(&mut self, ui: &mut egui::Ui) {
        let mut retry_id = None;
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("Completed Downloads")
                    .size(17.0)
                    .strong()
                    .color(TEXT_PRIMARY),
            );
            if !self.completed_downloads.is_empty() {
                ui.label(
                    RichText::new(self.count_labels.completed_header.as_str())
                        .size(12.5)
                        .family(FontFamily::Monospace)
                        .color(TEXT_MUTED),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let clear_btn = styled_secondary_btn(
                        "Clear",
                        TEXT_PRIMARY,
                        BORDER_HOVER,
                        Vec2::new(72.0, 28.0),
                    );
                    if ui.add(clear_btn).clicked() {
                        self.completed_downloads.clear();
                        // Persist immediately: a crash right after clearing must not
                        // resurrect the entries from disk on next launch.
                        self.persist_session();
                    }
                });
            }
        });
        ui.add_space(10.0);

        if self.completed_downloads.is_empty() {
            egui::Frame::none()
                .fill(BG_SURFACE)
                .rounding(Rounding::same(RADIUS_CARD))
                .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                .inner_margin(egui::Margin::same(18.0))
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.label(
                        RichText::new("No completed downloads yet.")
                            .size(13.0)
                            .color(TEXT_MUTED),
                    );
                });
        } else {
            egui::ScrollArea::vertical()
                .id_salt("completed_scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    for item in &self.completed_downloads {
                        if self.render_history_card(ui, item) {
                            retry_id = Some(item.id);
                        }
                        ui.add_space(8.0);
                    }
                });
        }
        if let Some(id) = retry_id {
            self.retry_failed_download(id);
        }
    }
}
