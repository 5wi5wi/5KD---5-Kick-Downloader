use super::super::widgets::{draw_brand_mark, draw_progress_row, styled_secondary_btn};
use super::FiveKdApp;
use crate::model::{
    UpdateReleaseInfo, UpdateState, ACCENT_GREEN, APP_VERSION, BG_SURFACE, BORDER_HOVER,
    BORDER_SUBTLE, GITHUB_REPO, INSTALLER_ASSET_NAME, RADIUS_CARD, STATUS_FAILED, TEXT_MUTED,
    TEXT_PRIMARY,
};
use crate::updater::format_bytes;
use eframe::egui::{self, Color32, FontFamily, FontId, RichText, Rounding, Stroke, Vec2};

impl FiveKdApp {
    pub(crate) fn render_about_tab(&mut self, ui: &mut egui::Ui) {
        egui::ScrollArea::vertical()
            .id_salt("about_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    draw_brand_mark(ui, 40.0);
                    ui.add_space(8.0);
                    ui.vertical(|ui| {
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("5KD - 5wi's Kick Downloader")
                                    .size(18.5)
                                    .strong()
                                    .color(TEXT_PRIMARY),
                            );
                            ui.label(
                                RichText::new(format!("· {}", APP_VERSION))
                                    .size(12.5)
                                    .family(FontFamily::Monospace)
                                    .color(ACCENT_GREEN),
                            );
                        });
                        ui.label(
                            RichText::new(
                                "Lightweight Kick.com VOD and clip downloader written in Rust.",
                            )
                            .size(13.0)
                            .color(TEXT_MUTED),
                        );
                    });
                });

                ui.add_space(18.0);

                // Software Updates Card (in-app GitHub release check + SHA-256 verified silent installer)
                let mut trigger_check = false;
                let mut trigger_update_info: Option<UpdateReleaseInfo> = None;
                let mut persist_update_prefs = false;

                egui::Frame::none()
                    .fill(BG_SURFACE)
                    .rounding(Rounding::same(RADIUS_CARD))
                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                    .inner_margin(egui::Margin::same(16.0))
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        ui.horizontal(|ui| {
                            ui.vertical(|ui| {
                                ui.label(
                                    RichText::new("Software Updates")
                                        .size(14.5)
                                        .strong()
                                        .color(TEXT_PRIMARY),
                                );
                                ui.label(
                                    RichText::new(format!(
                                        "Installed: {} · {}",
                                        APP_VERSION, INSTALLER_ASSET_NAME
                                    ))
                                    .size(11.5)
                                    .family(FontFamily::Monospace)
                                    .color(TEXT_MUTED),
                                );
                            });

                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    let busy = matches!(
                                        self.update_state,
                                        UpdateState::Checking
                                            | UpdateState::Downloading { .. }
                                            | UpdateState::Installing(_)
                                    );
                                    if let UpdateState::Available(info) = self.update_state.clone()
                                    {
                                        let install_clicked = ui
                                            .scope(|ui| {
                                                let w = &mut ui.visuals_mut().widgets;
                                                w.hovered.bg_fill = Color32::from_rgb(38, 255, 39);
                                                w.hovered.weak_bg_fill =
                                                    Color32::from_rgb(38, 255, 39);
                                                w.hovered.bg_stroke = Stroke::new(
                                                    1.0_f32,
                                                    Color32::from_rgb(38, 255, 39),
                                                );
                                                let install_btn = egui::Button::new(
                                                    RichText::new("Update & Restart")
                                                        .size(12.5)
                                                        .strong()
                                                        .color(Color32::BLACK),
                                                )
                                                .fill(ACCENT_GREEN)
                                                .stroke(Stroke::new(1.0_f32, ACCENT_GREEN))
                                                .rounding(Rounding::same(7.0))
                                                .min_size(Vec2::new(132.0, 30.0));
                                                ui.add(install_btn).clicked()
                                            })
                                            .inner;
                                        if install_clicked {
                                            trigger_update_info = Some(info);
                                        }
                                        ui.add_space(6.0);
                                    }

                                    let check_label = if matches!(
                                        self.update_state,
                                        UpdateState::Checking
                                    ) {
                                        "Checking..."
                                    } else {
                                        "Check for Updates"
                                    };
                                    let check_btn = styled_secondary_btn(
                                        check_label,
                                        if busy { TEXT_MUTED } else { TEXT_PRIMARY },
                                        BORDER_HOVER,
                                        Vec2::new(128.0, 30.0),
                                    );
                                    if ui.add_enabled(!busy, check_btn).clicked() {
                                        trigger_check = true;
                                    }
                                },
                            );
                        });

                        ui.add_space(10.0);

                        // Auto-check on launch checkbox
                        if ui
                            .checkbox(
                                &mut self.check_updates_on_launch,
                                RichText::new("Check for updates when app launches")
                                    .size(13.0)
                                    .color(TEXT_PRIMARY),
                            )
                            .changed()
                        {
                            persist_update_prefs = true;
                        }

                        // Show GitHub repo field only when built locally outside a GitHub repo
                        if GITHUB_REPO.is_empty() {
                            ui.add_space(8.0);
                            ui.horizontal(|ui| {
                                ui.label(RichText::new("GitHub Repo").size(12.0).color(TEXT_MUTED));
                                let resp = ui.add(
                                    egui::TextEdit::singleline(&mut self.github_repo)
                                        .hint_text("owner/repo")
                                        .desired_width(220.0)
                                        .font(FontId::monospace(12.0)),
                                );
                                if resp.lost_focus() {
                                    persist_update_prefs = true;
                                }
                            });
                        }

                        // Live updater status & direct download progress
                        match &self.update_state {
                            UpdateState::Idle => {}
                            UpdateState::Checking => {
                                ui.add_space(10.0);
                                ui.label(
                                    RichText::new(
                                        "Checking GitHub Releases for a newer version...",
                                    )
                                    .size(12.0)
                                    .family(FontFamily::Monospace)
                                    .color(TEXT_MUTED),
                                );
                            }
                            UpdateState::UpToDate(ver) => {
                                ui.add_space(10.0);
                                ui.label(
                                    RichText::new(format!(
                                        "You are on the latest version ({}).",
                                        ver
                                    ))
                                    .size(12.0)
                                    .family(FontFamily::Monospace)
                                    .color(ACCENT_GREEN),
                                );
                            }
                            UpdateState::Available(info) => {
                                ui.add_space(10.0);
                                let size_suffix = if info.asset_size > 0 {
                                    format!(" ({})", format_bytes(info.asset_size))
                                } else {
                                    String::new()
                                };
                                ui.label(
                                    RichText::new(format!(
                                        "New release {} ready — {}{}",
                                        info.tag_name, info.asset_name, size_suffix
                                    ))
                                    .size(12.5)
                                    .family(FontFamily::Monospace)
                                    .color(ACCENT_GREEN),
                                );
                                if !info.release_notes.is_empty() {
                                    ui.add_space(4.0);
                                    ui.label(
                                        RichText::new(&info.release_notes)
                                            .size(11.5)
                                            .color(TEXT_MUTED),
                                    );
                                }
                            }
                            UpdateState::Downloading {
                                tag_name,
                                asset_name,
                                downloaded,
                                total,
                            } => {
                                ui.add_space(10.0);
                                let progress = if *total > 0 {
                                    (*downloaded as f32 / *total as f32).clamp(0.0, 1.0)
                                } else {
                                    0.15
                                };
                                draw_progress_row(ui, progress);
                                ui.add_space(4.0);
                                let dl_status = if *total > 0 {
                                    format!(
                                        "Downloading {} ({}) — {} / {}",
                                        asset_name,
                                        tag_name,
                                        format_bytes(*downloaded),
                                        format_bytes(*total)
                                    )
                                } else {
                                    format!(
                                        "Downloading {} ({}) — {}",
                                        asset_name,
                                        tag_name,
                                        format_bytes(*downloaded)
                                    )
                                };
                                ui.label(
                                    RichText::new(dl_status)
                                        .size(11.5)
                                        .family(FontFamily::Monospace)
                                        .color(TEXT_MUTED),
                                );
                            }
                            UpdateState::Installing(tag_name) => {
                                ui.add_space(10.0);
                                draw_progress_row(ui, 1.0);
                                ui.add_space(4.0);
                                ui.label(
                                    RichText::new(format!(
                                        "Installing {}, cleaning up temporary files, and restarting...",
                                        tag_name
                                    ))
                                    .size(12.0)
                                    .family(FontFamily::Monospace)
                                    .color(ACCENT_GREEN),
                                );
                            }
                            UpdateState::Error(err) => {
                                ui.add_space(10.0);
                                ui.label(
                                    RichText::new(err)
                                        .size(12.0)
                                        .family(FontFamily::Monospace)
                                        .color(STATUS_FAILED),
                                );
                            }
                        }
                    });

                if persist_update_prefs {
                    self.persist_config();
                }
                if trigger_check {
                    self.check_for_updates();
                }
                if let Some(info) = trigger_update_info {
                    self.start_in_app_update(info);
                }

                ui.add_space(12.0);

                egui::Frame::none()
                    .fill(BG_SURFACE)
                    .rounding(Rounding::same(RADIUS_CARD))
                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                    .inner_margin(egui::Margin::same(16.0))
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        ui.label(
                            RichText::new("Architecture & Engine")
                                .size(14.5)
                                .strong()
                                .color(TEXT_PRIMARY),
                        );
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new(
                                "Built natively in Rust using eframe/egui, reqwest (rustls), rfd, arboard, yt-dlp, and ffmpeg for low-resource HLS stream downloading and lossless time slicing.",
                            )
                            .size(13.0)
                            .color(TEXT_MUTED),
                        );
                    });

                ui.add_space(12.0);

                egui::Frame::none()
                    .fill(BG_SURFACE)
                    .rounding(Rounding::same(RADIUS_CARD))
                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                    .inner_margin(egui::Margin::same(16.0))
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        ui.label(
                            RichText::new("Credits & Acknowledgments")
                                .size(14.5)
                                .strong()
                                .color(TEXT_PRIMARY),
                        );
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new(
                                "M3U8 URL Extractor logic powered by kickvod-extractor by mortyobnoxious:",
                            )
                            .size(13.0)
                            .color(TEXT_MUTED),
                        );
                        ui.add_space(4.0);
                        ui.hyperlink("https://github.com/mortyobnoxious/kickvod-extractor");
                    });

                ui.add_space(12.0);

                egui::Frame::none()
                    .fill(BG_SURFACE)
                    .rounding(Rounding::same(RADIUS_CARD))
                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                    .inner_margin(egui::Margin::same(16.0))
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("License")
                                    .size(14.5)
                                    .strong()
                                    .color(TEXT_PRIMARY),
                            );
                            ui.label(
                                RichText::new("· GNU GPL-3.0")
                                    .size(12.5)
                                    .family(FontFamily::Monospace)
                                    .color(ACCENT_GREEN),
                            );
                        });
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new(
                                "5KD - 5wi's Kick Downloader is free software: you can redistribute it and/or modify it under the terms of the GNU General Public License as published by the Free Software Foundation, version 3 of the License (GPL-3.0).",
                            )
                            .size(13.0)
                            .color(TEXT_MUTED),
                        );
                        ui.add_space(4.0);
                        ui.hyperlink("https://www.gnu.org/licenses/gpl-3.0.en.html");
                    });
            });
    }
}
