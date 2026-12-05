use eframe::egui::{self, Color32, FontFamily, FontId, RichText, Rounding, Sense, Stroke, Vec2};
use std::path::Path;
use std::time::{Duration, Instant};

use crate::config::{ContainerExt, Resolution};
use crate::deps::BootstrapPhase;
use crate::extract::looks_like_supported_preview_url;
use crate::model::{
    DownloadItem, DownloadStatus, Tab, TrimHandle, UpdateReleaseInfo, UpdateState, VodPreviewState,
    ACCENT_GREEN, ACCENT_TINT, BG_CANVAS, BG_ELEVATED, BG_SURFACE, BORDER_HOVER, BORDER_SUBTLE,
    GITHUB_REPO, INSTALLER_ASSET_NAME, RADIUS_CARD, STATUS_CANCELED, STATUS_FAILED, TEXT_MUTED,
    TEXT_PRIMARY, APP_VERSION,
};
use crate::process::{open_output_folder, read_clipboard_text};
use crate::updater::format_bytes;

use super::widgets::{
    draw_brand_mark, draw_nav_icon, draw_progress_row, draw_progress_row_colored,
    styled_secondary_btn,
};
use super::FiveKdApp;

fn last_checked_label(raw: Option<u64>) -> String {
    let Some(checked) = raw else {
        return "Never checked".to_string();
    };
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(checked);
    let elapsed = now.saturating_sub(checked);
    if elapsed < 60 {
        "Checked just now".to_string()
    } else if elapsed < 3600 {
        format!("Checked {}m ago", elapsed / 60)
    } else {
        format!("Checked {}h ago", elapsed / 3600)
    }
}

impl FiveKdApp {
    pub(crate) fn render_history_card(&self, ui: &mut egui::Ui, item: &DownloadItem) {
        egui::Frame::none()
            .fill(BG_SURFACE)
            .rounding(Rounding::same(RADIUS_CARD))
            .stroke(Stroke::new(1.0, BORDER_SUBTLE))
            .inner_margin(egui::Margin::symmetric(16.0, 12.0))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.horizontal(|ui| {
                    let show_open_btn =
                        !item.output_path.is_empty() && item.status == DownloadStatus::Completed;
                    let open_btn_w = if show_open_btn { 96.0 + 12.0 } else { 0.0 };
                    let info_w = (ui.available_width() - open_btn_w).max(80.0);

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

                    if show_open_btn {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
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
                        });
                    }
                });
            });
    }

    pub(crate) fn render_sidebar(&mut self, ctx: &egui::Context) {
        egui::SidePanel::left("sidebar")
            .resizable(false)
            .exact_width(220.0)
            .frame(
                egui::Frame::none()
                    .fill(BG_CANVAS)
                    .inner_margin(egui::Margin::symmetric(14.0, 18.0))
                    .stroke(Stroke::new(1.0, BORDER_SUBTLE)),
            )
            .show(ctx, |ui| {
                // Header Brand Block (single source of branding — no redundant top bar)
                ui.horizontal(|ui| {
                    draw_brand_mark(ui, 32.0);
                    ui.add_space(4.0);
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 1.0;
                        ui.label(
                            RichText::new("5KD")
                                .size(17.5)
                                .strong()
                                .color(TEXT_PRIMARY),
                        );
                        ui.label(
                            RichText::new("Kick Downloader")
                                .size(11.0)
                                .color(TEXT_MUTED),
                        );
                    });
                });

                ui.add_space(22.0);

                // Primary Navigation Tabs (reusing cached count labels)
                let has_update_badge = matches!(
                    self.update_state,
                    UpdateState::Available(_) | UpdateState::Downloading { .. }
                );
                let nav_items: [(Tab, &str, Option<&str>); 5] = [
                    (
                        Tab::Downloads,
                        "Downloads",
                        if self.active_downloads.is_empty() {
                            None
                        } else {
                            Some(self.count_labels.active_badge.as_str())
                        },
                    ),
                    (
                        Tab::Channels,
                        "Channels",
                        if self.channels_state.channels.is_empty() {
                            None
                        } else {
                            Some(self.count_labels.channels_badge.as_str())
                        },
                    ),
                    (
                        Tab::Terminal,
                        "Terminal",
                        if self.terminal_logs.is_empty() {
                            None
                        } else {
                            Some(self.count_labels.logs_badge.as_str())
                        },
                    ),
                    (
                        Tab::Completed,
                        "Completed",
                        if self.completed_downloads.is_empty() {
                            None
                        } else {
                            Some(self.count_labels.completed_badge.as_str())
                        },
                    ),
                    (
                        Tab::About,
                        "About",
                        if has_update_badge { Some("1") } else { None },
                    ),
                ];

                let mut next_tab = self.current_tab;
                for (tab, label, badge_opt) in nav_items {
                    let is_selected = self.current_tab == tab;
                    let fg = if is_selected { ACCENT_GREEN } else { TEXT_MUTED };
                    let bg_fill = if is_selected {
                        ACCENT_TINT
                    } else {
                        Color32::TRANSPARENT
                    };

                    let btn_res = egui::Frame::none()
                        .fill(bg_fill)
                        .rounding(Rounding {
                            nw: 0.0,
                            sw: 0.0,
                            ne: 7.0,
                            se: 7.0,
                        })
                        .inner_margin(egui::Margin::symmetric(12.0, 9.0))
                        .show(ui, |ui| {
                            ui.set_min_width(ui.available_width());
                            ui.horizontal(|ui| {
                                draw_nav_icon(ui, tab, 17.0, fg);
                                ui.add_space(4.0);
                                let text = RichText::new(label).size(13.5).color(fg);
                                ui.label(if is_selected { text.strong() } else { text });

                                if let Some(badge) = badge_opt {
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            ui.label(
                                                RichText::new(badge)
                                                    .size(11.0)
                                                    .family(FontFamily::Monospace)
                                                    .color(if is_selected {
                                                        ACCENT_GREEN
                                                    } else {
                                                        TEXT_MUTED
                                                    }),
                                            );
                                        },
                                    );
                                }
                            });
                        });

                    let interact = btn_res.response.interact(Sense::click());
                    if interact.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }

                    if is_selected {
                        ui.painter().vline(
                            btn_res.response.rect.left(),
                            btn_res.response.rect.y_range(),
                            Stroke::new(2.5, ACCENT_GREEN),
                        );
                    } else if interact.hovered() {
                        ui.painter().vline(
                            btn_res.response.rect.left(),
                            btn_res.response.rect.y_range(),
                            Stroke::new(2.0, BORDER_HOVER),
                        );
                    }

                    if interact.clicked() {
                        next_tab = tab;
                    }
                    ui.add_space(2.0);
                }
                self.current_tab = next_tab;

                // Sidebar Footer: Compact Zoom Stepper pinned to bottom
                let mut zoom_changed = false;
                ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
                    egui::Frame::none()
                        .fill(BG_SURFACE)
                        .rounding(Rounding::same(8.0))
                        .stroke(Stroke::new(1.0, BORDER_SUBTLE))
                        .inner_margin(egui::Margin::symmetric(10.0, 8.0))
                        .show(ui, |ui| {
                            ui.set_min_width(ui.available_width());
                            ui.horizontal(|ui| {
                                ui.label(RichText::new("Zoom").size(12.0).color(TEXT_MUTED));
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        let zoom_in = egui::Button::new(
                                            RichText::new("+")
                                                .size(13.0)
                                                .family(FontFamily::Monospace)
                                                .strong()
                                                .color(if self.zoom_percent < 150 {
                                                    TEXT_PRIMARY
                                                } else {
                                                    TEXT_MUTED
                                                }),
                                        )
                                        .fill(BG_ELEVATED)
                                        .stroke(Stroke::new(1.0, BORDER_SUBTLE))
                                        .rounding(Rounding::same(5.0))
                                        .min_size(Vec2::new(24.0, 22.0));

                                        if ui.add_enabled(self.zoom_percent < 150, zoom_in).clicked()
                                        {
                                            self.zoom_percent = (self.zoom_percent + 10).min(150);
                                            zoom_changed = true;
                                        }

                                        ui.label(
                                            RichText::new(self.zoom_label.as_str())
                                                .size(11.5)
                                                .family(FontFamily::Monospace)
                                                .color(ACCENT_GREEN),
                                        );

                                        let zoom_out = egui::Button::new(
                                            RichText::new("-")
                                                .size(13.0)
                                                .family(FontFamily::Monospace)
                                                .strong()
                                                .color(if self.zoom_percent > 100 {
                                                    TEXT_PRIMARY
                                                } else {
                                                    TEXT_MUTED
                                                }),
                                        )
                                        .fill(BG_ELEVATED)
                                        .stroke(Stroke::new(1.0, BORDER_SUBTLE))
                                        .rounding(Rounding::same(5.0))
                                        .min_size(Vec2::new(24.0, 22.0));

                                        if ui
                                            .add_enabled(self.zoom_percent > 100, zoom_out)
                                            .clicked()
                                        {
                                            self.zoom_percent =
                                                self.zoom_percent.saturating_sub(10).max(100);
                                            zoom_changed = true;
                                        }
                                    },
                                );
                            });
                        });
                });
                if zoom_changed {
                    self.persist_config();
                }
            });
    }

    pub(crate) fn render_update_banner(&mut self, ui: &mut egui::Ui) {
        if self.current_tab != Tab::About && !self.update_banner_dismissed {
            if let UpdateState::Available(info) = self.update_state.clone() {
                let mut trigger_install = false;
                egui::Frame::none()
                    .fill(ACCENT_TINT)
                    .rounding(Rounding::same(RADIUS_CARD))
                    .stroke(Stroke::new(1.0, ACCENT_GREEN))
                    .inner_margin(egui::Margin::symmetric(14.0, 9.0))
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(format!("Update {} available", info.tag_name))
                                    .size(13.0)
                                    .strong()
                                    .color(ACCENT_GREEN),
                            );
                            ui.label(
                                RichText::new(format!("· {}", info.asset_name))
                                    .size(11.5)
                                    .family(FontFamily::Monospace)
                                    .color(TEXT_MUTED),
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    let later_btn = styled_secondary_btn(
                                        "Later",
                                        TEXT_MUTED,
                                        BORDER_HOVER,
                                        Vec2::new(56.0, 28.0),
                                    );
                                    if ui.add(later_btn).clicked() {
                                        self.update_banner_dismissed = true;
                                    }
                                    let upd_btn = egui::Button::new(
                                        RichText::new("Update & Restart")
                                            .size(12.0)
                                            .strong()
                                            .color(Color32::BLACK),
                                    )
                                    .fill(ACCENT_GREEN)
                                    .stroke(Stroke::new(1.0, ACCENT_GREEN))
                                    .rounding(Rounding::same(7.0))
                                    .min_size(Vec2::new(124.0, 28.0));
                                    if ui.add(upd_btn).clicked() {
                                        trigger_install = true;
                                    }
                                },
                            );
                        });
                    });
                if trigger_install {
                    self.current_tab = Tab::About;
                    self.start_in_app_update(info);
                }
                ui.add_space(12.0);
            }
        }
    }

    pub(crate) fn render_dependency_banner(&mut self, ui: &mut egui::Ui) {
        let phase = self.dependency_phase.clone();
        match phase {
            BootstrapPhase::Unknown | BootstrapPhase::Ready { .. } => {}
            BootstrapPhase::Checking => {
                egui::Frame::none()
                    .fill(BG_SURFACE)
                    .rounding(Rounding::same(RADIUS_CARD))
                    .stroke(Stroke::new(1.0, BORDER_SUBTLE))
                    .inner_margin(egui::Margin::symmetric(14.0, 10.0))
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        ui.label(
                            RichText::new("Checking yt-dlp and ffmpeg...")
                                .size(12.5)
                                .family(FontFamily::Monospace)
                                .color(TEXT_MUTED),
                        );
                    });
                ui.add_space(10.0);
            }
            BootstrapPhase::Installing {
                tool,
                progress,
                status,
            } => {
                egui::Frame::none()
                    .fill(BG_SURFACE)
                    .rounding(Rounding::same(RADIUS_CARD))
                    .stroke(Stroke::new(1.0, ACCENT_GREEN))
                    .inner_margin(egui::Margin::symmetric(14.0, 10.0))
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(format!("Setting up {}", tool.name()))
                                    .size(12.5)
                                    .strong()
                                    .color(TEXT_PRIMARY),
                            );
                            ui.label(
                                RichText::new(status)
                                    .size(11.5)
                                    .family(FontFamily::Monospace)
                                    .color(TEXT_MUTED),
                            );
                        });
                        ui.add_space(6.0);
                        draw_progress_row(ui, progress);
                    });
                ui.add_space(10.0);
            }
            BootstrapPhase::Failed { message } => {
                egui::Frame::none()
                    .fill(BG_SURFACE)
                    .rounding(Rounding::same(RADIUS_CARD))
                    .stroke(Stroke::new(1.0, STATUS_FAILED))
                    .inner_margin(egui::Margin::symmetric(14.0, 10.0))
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        ui.horizontal(|ui| {
                            let retry_w = 72.0;
                            let text_w = (ui.available_width() - retry_w - 10.0).max(80.0);
                            ui.allocate_ui_with_layout(
                                Vec2::new(text_w, 0.0),
                                egui::Layout::top_down(egui::Align::Min),
                                |ui| {
                                    ui.set_max_width(text_w);
                                    ui.label(
                                        RichText::new("Tool setup failed")
                                            .size(12.5)
                                            .strong()
                                            .color(STATUS_FAILED),
                                    );
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(&message)
                                                .size(11.5)
                                                .family(FontFamily::Monospace)
                                                .color(TEXT_MUTED),
                                        )
                                        .truncate(),
                                    );
                                },
                            );
                            if ui
                                .add(styled_secondary_btn(
                                    "Retry",
                                    ACCENT_GREEN,
                                    ACCENT_GREEN,
                                    Vec2::new(retry_w, 28.0),
                                ))
                                .clicked()
                            {
                                self.start_dependency_bootstrap();
                            }
                        });
                    });
                ui.add_space(10.0);
            }
        }
    }

    pub(crate) fn render_downloads_tab(&mut self, ctx: &egui::Context, ui: &mut egui::Ui) {
        let folder_selected = self.has_chosen_folder();
        let can_download = folder_selected && !self.url_input.trim().is_empty();

        self.render_dependency_banner(ui);

        // Cohesive Broadcast Console Control Card (URL Input + Stream Options + Output Destination)
        let mut config_dirty = false;
        egui::Frame::none()
            .fill(BG_SURFACE)
            .rounding(Rounding::same(RADIUS_CARD))
            .stroke(Stroke::new(1.0, BORDER_SUBTLE))
            .inner_margin(egui::Margin::symmetric(14.0, 10.0))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());

                // Row 1: Primary URL Bar [Input | Paste | Download]
                ui.horizontal(|ui| {
                    let paste_w = 72.0;
                    let dl_w = 104.0;
                    let spacing = ui.spacing().item_spacing.x;
                    let input_w = (ui.available_width() - paste_w - dl_w - spacing * 2.0).max(100.0);

                    let text_edit = egui::TextEdit::singleline(&mut self.url_input)
                        .hint_text("Paste Kick VOD or clip URL here...")
                        .frame(false)
                        .font(FontId::proportional(14.5))
                        .desired_width(input_w)
                        .min_size(Vec2::new(input_w, 34.0))
                        .vertical_align(egui::Align::Center);

                    let resp = ui.add(text_edit);
                    if resp.lost_focus()
                        && ui.input(|i| i.key_pressed(egui::Key::Enter))
                        && can_download
                    {
                        self.start_download();
                    }

                    // One-Click Paste button
                    let paste_btn = styled_secondary_btn(
                        "Paste",
                        TEXT_PRIMARY,
                        BORDER_HOVER,
                        Vec2::new(paste_w, 34.0),
                    );
                    if ui
                        .add(paste_btn)
                        .on_hover_text("Paste URL from clipboard")
                        .clicked()
                    {
                        if let Some(clip) = read_clipboard_text() {
                            self.url_input = clip.clone();
                            self.last_observed_url = clip.trim().to_string();
                            self.paste_notice = None;
                            if looks_like_supported_preview_url(&clip) {
                                self.trigger_vod_preview(clip);
                            } else {
                                self.dismiss_vod_preview();
                            }
                        } else {
                            self.paste_notice =
                                Some(("Clipboard is empty".to_string(), Instant::now()));
                            ctx.request_repaint_after(Duration::from_secs(2));
                        }
                    }

                    // Primary CTA: Download
                    let dl_clicked = ui
                        .scope(|ui| {
                            if can_download {
                                let w = &mut ui.visuals_mut().widgets;
                                w.hovered.bg_fill = Color32::from_rgb(38, 255, 39);
                                w.hovered.weak_bg_fill = Color32::from_rgb(38, 255, 39);
                                w.hovered.bg_stroke =
                                    Stroke::new(1.0, Color32::from_rgb(38, 255, 39));
                                w.active.bg_fill = Color32::from_rgb(0, 200, 1);
                                w.active.weak_bg_fill = Color32::from_rgb(0, 200, 1);
                                w.active.bg_stroke = Stroke::new(1.0, Color32::from_rgb(0, 200, 1));
                            }
                            let dl_btn = egui::Button::new(
                                RichText::new(if can_download {
                                    "▶ Download"
                                } else {
                                    "Download"
                                })
                                .size(if can_download { 14.0 } else { 13.5 })
                                .strong()
                                .color(if can_download {
                                    Color32::BLACK
                                } else {
                                    TEXT_MUTED
                                }),
                            )
                            .fill(if can_download {
                                ACCENT_GREEN
                            } else {
                                BG_ELEVATED
                            })
                            .stroke(Stroke::new(
                                if can_download { 1.5 } else { 1.0 },
                                if can_download {
                                    Color32::from_rgb(130, 255, 131)
                                } else {
                                    BORDER_SUBTLE
                                },
                            ))
                            .rounding(Rounding::same(8.0))
                            .min_size(Vec2::new(dl_w, 34.0));

                            let resp = ui.add_enabled(can_download, dl_btn)
                                .on_disabled_hover_text(if !folder_selected {
                                    "Choose an output folder below before downloading"
                                } else {
                                    "Paste a Kick VOD or clip URL to download"
                                });
                            if can_download {
                                ui.painter().rect_stroke(
                                    resp.rect.expand(2.0),
                                    Rounding::same(10.0),
                                    Stroke::new(1.5, Color32::from_rgba_unmultiplied(0, 231, 1, 70)),
                                );
                            }
                            resp.clicked()
                        })
                        .inner;

                    if dl_clicked {
                        self.start_download();
                    }
                });

                if let Some((notice, _)) = &self.paste_notice {
                    ui.add_space(4.0);
                    ui.label(RichText::new(notice).size(11.5).color(STATUS_CANCELED));
                }

                ui.add_space(8.0);
                let (sep1, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), egui::Sense::hover());
                ui.painter().hline(sep1.x_range(), sep1.center().y, Stroke::new(1.0, BORDER_SUBTLE));
                ui.add_space(8.0);

                // Row 2: Stream Options Strip (Start Time, End Time, Quality, Format)
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(8.0, 8.0);

                    ui.label(RichText::new("Start").size(12.5).color(TEXT_MUTED));
                    let start_resp = ui.add(
                        egui::TextEdit::singleline(&mut self.start_time)
                            .hint_text("00:00:00")
                            .desired_width(92.0)
                            .min_size(Vec2::new(92.0, 28.0))
                            .vertical_align(egui::Align::Center)
                            .font(FontId::monospace(12.0)),
                    );

                    ui.add_space(8.0);
                    ui.label(RichText::new("End").size(12.5).color(TEXT_MUTED));
                    let end_resp = ui.add(
                        egui::TextEdit::singleline(&mut self.end_time)
                            .hint_text("HH:MM:SS")
                            .desired_width(92.0)
                            .min_size(Vec2::new(92.0, 28.0))
                            .vertical_align(egui::Align::Center)
                            .font(FontId::monospace(12.0)),
                    );

                    let preview_dur = match &self.preview_state {
                        VodPreviewState::Ready(d) => {
                            d.meta.duration_secs.filter(|&v| v.is_finite() && v > 0.5)
                        }
                        _ => None,
                    };
                    if let Some(dur) = preview_dur {
                        if start_resp.changed() {
                            self.trim_active_handle = TrimHandle::Start;
                            let (s, _) = self.resolve_trim_bounds(dur);
                            self.trim_preview_until =
                                Some(Instant::now() + Duration::from_millis(2000));
                            self.schedule_seek_frame_preview(s, dur, false, ui.ctx());
                            ui.ctx().request_repaint_after(Duration::from_millis(2050));
                        } else if end_resp.changed() {
                            self.trim_active_handle = TrimHandle::End;
                            let (_, e) = self.resolve_trim_bounds(dur);
                            self.trim_preview_until =
                                Some(Instant::now() + Duration::from_millis(2000));
                            self.schedule_seek_frame_preview(e, dur, false, ui.ctx());
                            ui.ctx().request_repaint_after(Duration::from_millis(2050));
                        }
                    }

                    ui.add_space(8.0);
                    ui.label(RichText::new("Quality").size(12.5).color(TEXT_MUTED));
                    egui::ComboBox::from_id_salt("resolution_combo")
                        .width(152.0)
                        .selected_text(
                            RichText::new(self.resolution.label())
                                .size(12.0)
                                .family(FontFamily::Monospace)
                                .strong()
                                .color(ACCENT_GREEN),
                        )
                        .show_ui(ui, |ui| {
                            for r in Resolution::ALL {
                                let is_sel = self.resolution == r;
                                let item_btn = egui::Button::new(
                                    RichText::new(r.label())
                                        .size(12.0)
                                        .family(FontFamily::Monospace)
                                        .color(if is_sel { ACCENT_GREEN } else { TEXT_PRIMARY }),
                                )
                                .fill(if is_sel { ACCENT_TINT } else { BG_SURFACE })
                                .stroke(if is_sel {
                                    Stroke::new(1.0, ACCENT_GREEN)
                                } else {
                                    Stroke::NONE
                                })
                                .rounding(Rounding::same(5.0))
                                .min_size(Vec2::new(146.0, 26.0));

                                if ui.add(item_btn).clicked() {
                                    if self.resolution != r {
                                        self.resolution = r;
                                        config_dirty = true;
                                    }
                                    ui.close_menu();
                                }
                            }
                        });

                    ui.add_space(8.0);
                    ui.label(RichText::new("Format").size(12.5).color(TEXT_MUTED));
                    for ext in ContainerExt::ALL {
                        let selected = self.container_ext == ext;
                        let btn = egui::Button::new(
                            RichText::new(ext.dot_upper())
                                .size(11.5)
                                .family(FontFamily::Monospace)
                                .strong()
                                .color(if selected { ACCENT_GREEN } else { TEXT_MUTED }),
                        )
                        .fill(if selected { ACCENT_TINT } else { BG_ELEVATED })
                        .stroke(Stroke::new(
                            1.0,
                            if selected {
                                ACCENT_GREEN
                            } else {
                                BORDER_SUBTLE
                            },
                        ))
                        .rounding(Rounding::same(6.0))
                        .min_size(Vec2::new(50.0, 28.0));

                        if ui.add(btn).clicked() && self.container_ext != ext {
                            self.container_ext = ext;
                            config_dirty = true;
                        }
                    }
                });

                ui.add_space(8.0);
                let (sep2, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), egui::Sense::hover());
                ui.painter().hline(sep2.x_range(), sep2.center().y, Stroke::new(1.0, BORDER_SUBTLE));
                ui.add_space(8.0);

                // Row 3: Output Destination Row
                ui.horizontal(|ui| {
                    let btn_w = 114.0;
                    let left_w = (ui.available_width() - btn_w - 12.0).max(100.0);

                    ui.allocate_ui_with_layout(
                        Vec2::new(left_w, 30.0),
                        egui::Layout::left_to_right(egui::Align::Center),
                        |ui| {
                            ui.set_max_width(left_w);
                            ui.label(RichText::new("Output Folder").size(12.5).color(TEXT_MUTED));
                            ui.add_space(6.0);
                            let display_path = if folder_selected {
                                self.output_path.as_str()
                            } else {
                                "Required: click Choose Folder to set destination..."
                            };
                            ui.add(
                                egui::Label::new(
                                    RichText::new(display_path)
                                        .size(12.0)
                                        .family(FontFamily::Monospace)
                                        .color(if folder_selected {
                                            TEXT_PRIMARY
                                        } else {
                                            TEXT_MUTED
                                        }),
                                )
                                .truncate(),
                            );
                        },
                    );

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let folder_btn = styled_secondary_btn(
                            "Choose Folder",
                            if folder_selected {
                                TEXT_PRIMARY
                            } else {
                                ACCENT_GREEN
                            },
                            if folder_selected {
                                BORDER_HOVER
                            } else {
                                ACCENT_GREEN
                            },
                            Vec2::new(btn_w, 30.0),
                        );

                        if ui.add(folder_btn).clicked() {
                            let mut dialog = rfd::FileDialog::new();
                            if folder_selected && Path::new(&self.output_path).is_dir() {
                                dialog = dialog.set_directory(&self.output_path);
                            }
                            if let Some(folder) = dialog.pick_folder() {
                                let chosen = folder.display().to_string();
                                self.output_path = chosen.clone();
                                self.persist_config();
                                self.push_log(format!(
                                    "[config] Saved output destination: {}",
                                    chosen
                                ));
                            }
                        }
                    });
                });

                ui.add_space(8.0);
                if ui
                    .checkbox(
                        &mut self.auto_resume,
                        RichText::new("Auto-resume interrupted downloads on launch")
                            .size(12.0)
                            .color(TEXT_MUTED),
                    )
                    .changed()
                {
                    config_dirty = true;
                }
            });
        if config_dirty {
            self.persist_config();
        }

        ui.add_space(12.0);

        // 1b. VOD Metadata Panel (auto-appears when a Kick VOD/Clip/M3U8 URL is pasted)
        self.render_vod_metadata_panel(ui);

        ui.add_space(18.0);

        // 4. Scrollable Queue & Recent Downloads Region
        let mut bulk_start = false;
        let mut bulk_cancel = false;
        egui::ScrollArea::vertical()
            .id_salt("downloads_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("Active Queue")
                            .size(15.0)
                            .strong()
                            .color(TEXT_PRIMARY),
                    );
                    if !self.active_downloads.is_empty() {
                        ui.label(
                            RichText::new(self.count_labels.active_header.as_str())
                                .size(13.0)
                                .family(FontFamily::Monospace)
                                .color(ACCENT_GREEN),
                        );
                    }
                    let has_queued = self.active_downloads.iter().any(|item| {
                        matches!(
                            item.status,
                            DownloadStatus::Queued | DownloadStatus::Interrupted
                        )
                    });
                    if has_queued {
                        ui.with_layout(
                            egui::Layout::right_to_left(egui::Align::Center),
                            |ui| {
                                if ui
                                    .add(styled_secondary_btn(
                                        "Cancel Queue",
                                        STATUS_FAILED,
                                        BORDER_HOVER,
                                        Vec2::new(92.0, 24.0),
                                    ))
                                    .clicked()
                                {
                                    bulk_cancel = true;
                                }
                                if ui
                                    .add(styled_secondary_btn(
                                        "Start All",
                                        ACCENT_GREEN,
                                        ACCENT_GREEN,
                                        Vec2::new(78.0, 24.0),
                                    ))
                                    .clicked()
                                {
                                    bulk_start = true;
                                }
                            },
                        );
                    }
                });
                ui.add_space(8.0);

                if self.active_downloads.is_empty() {
                    egui::Frame::none()
                        .fill(BG_SURFACE)
                        .rounding(Rounding::same(RADIUS_CARD))
                        .stroke(Stroke::new(1.0, BORDER_SUBTLE))
                        .inner_margin(egui::Margin::symmetric(16.0, 14.0))
                        .show(ui, |ui| {
                            ui.set_min_width(ui.available_width());
                            ui.horizontal(|ui| {
                                egui::Frame::none()
                                    .fill(BG_ELEVATED)
                                    .rounding(Rounding::same(7.0))
                                    .stroke(Stroke::new(1.0, BORDER_SUBTLE))
                                    .inner_margin(egui::Margin::same(8.0))
                                    .show(ui, |ui| {
                                        draw_nav_icon(
                                            ui,
                                            Tab::Downloads,
                                            16.0,
                                            if folder_selected {
                                                ACCENT_GREEN
                                            } else {
                                                TEXT_MUTED
                                            },
                                        );
                                    });
                                ui.add_space(10.0);
                                ui.vertical(|ui| {
                                    ui.label(
                                        RichText::new(if folder_selected {
                                            "Queue is idle"
                                        } else {
                                            "Output folder required"
                                        })
                                        .size(13.0)
                                        .strong()
                                        .color(TEXT_PRIMARY),
                                    );
                                    ui.label(
                                        RichText::new(if folder_selected {
                                            "Paste any Kick VOD, clip, or .m3u8 URL above to start."
                                        } else {
                                            "Choose an output folder above, then paste any Kick URL to start."
                                        })
                                        .size(12.0)
                                        .color(TEXT_MUTED),
                                    );
                                });
                            });
                        });
                } else {
                    let mut toggle_pause_target_id: Option<usize> = None;
                    let mut cancel_target_id: Option<usize> = None;
                    let mut start_target_id: Option<usize> = None;

                    for item in &self.active_downloads {
                        egui::Frame::none()
                            .fill(BG_SURFACE)
                            .rounding(Rounding::same(RADIUS_CARD))
                            .stroke(Stroke::new(1.0, BORDER_SUBTLE))
                            .inner_margin(egui::Margin::same(14.0))
                            .show(ui, |ui| {
                                ui.set_min_width(ui.available_width());
                                ui.horizontal(|ui| {
                                    let cancel_w = 72.0;
                                    let pause_w = 76.0;
                                    let title_w =
                                        (ui.available_width() - cancel_w - pause_w - 18.0)
                                            .max(80.0);
                                    ui.allocate_ui_with_layout(
                                        Vec2::new(title_w, 28.0),
                                        egui::Layout::left_to_right(egui::Align::Center),
                                        |ui| {
                                            ui.set_max_width(title_w);
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(&item.title)
                                                        .size(13.5)
                                                        .strong()
                                                        .color(TEXT_PRIMARY),
                                                )
                                                .truncate(),
                                            );
                                        },
                                    );

                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            let cancel_btn = styled_secondary_btn(
                                                "Cancel",
                                                STATUS_FAILED,
                                                BORDER_HOVER,
                                                Vec2::new(cancel_w, 28.0),
                                            );
                                            if ui.add(cancel_btn).clicked() {
                                                cancel_target_id = Some(item.id);
                                            }

                                            ui.add_space(6.0);

                                            if item.status == DownloadStatus::Active {
                                                let (pause_lbl, pause_color, pause_border) =
                                                    if item.paused {
                                                        ("Resume", ACCENT_GREEN, ACCENT_GREEN)
                                                    } else {
                                                        ("Pause", STATUS_CANCELED, BORDER_HOVER)
                                                    };
                                                let pause_btn = styled_secondary_btn(
                                                    pause_lbl,
                                                    pause_color,
                                                    pause_border,
                                                    Vec2::new(pause_w, 28.0),
                                                );
                                                if ui.add(pause_btn).clicked() {
                                                    toggle_pause_target_id = Some(item.id);
                                                }
                                            } else if matches!(
                                                item.status,
                                                DownloadStatus::Queued | DownloadStatus::Interrupted
                                            ) {
                                                let start_btn = styled_secondary_btn(
                                                    if item.status == DownloadStatus::Interrupted {
                                                        "Resume"
                                                    } else {
                                                        "Start"
                                                    },
                                                    ACCENT_GREEN,
                                                    ACCENT_GREEN,
                                                    Vec2::new(pause_w, 28.0),
                                                );
                                                if ui.add(start_btn).clicked() {
                                                    start_target_id = Some(item.id);
                                                }
                                            }
                                        },
                                    );
                                });
                                ui.add_space(8.0);
                                draw_progress_row_colored(
                                    ui,
                                    item.progress,
                                    if item.paused {
                                        STATUS_CANCELED
                                    } else {
                                        ACCENT_GREEN
                                    },
                                );
                                ui.add_space(6.0);
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new(item.specs.as_str())
                                            .size(11.5)
                                            .family(FontFamily::Monospace)
                                            .color(ACCENT_GREEN),
                                    );
                                    if item.paused {
                                        ui.label(RichText::new("·").size(11.5).color(TEXT_MUTED));
                                        ui.label(
                                            RichText::new("Paused")
                                                .size(11.5)
                                                .family(FontFamily::Monospace)
                                                .strong()
                                                .color(STATUS_CANCELED),
                                        );
                                    }
                                    ui.label(RichText::new("·").size(11.5).color(TEXT_MUTED));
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
                            });
                        ui.add_space(8.0);
                    }

                    if let Some(id_to_toggle) = toggle_pause_target_id {
                        self.toggle_pause_download(id_to_toggle);
                    }
                    if let Some(id_to_start) = start_target_id {
                        self.start_queued_download(id_to_start);
                    }
                    if let Some(id_to_cancel) = cancel_target_id {
                        self.cancel_download(id_to_cancel);
                    }
                }

                ui.add_space(18.0);

                // Recent Downloads Section
                ui.label(
                    RichText::new("Recent Downloads")
                        .size(15.0)
                        .strong()
                        .color(TEXT_PRIMARY),
                );
                ui.add_space(8.0);

                if self.completed_downloads.is_empty() {
                    egui::Frame::none()
                        .fill(BG_SURFACE)
                        .rounding(Rounding::same(RADIUS_CARD))
                        .stroke(Stroke::new(1.0, BORDER_SUBTLE))
                        .inner_margin(egui::Margin::symmetric(16.0, 14.0))
                        .show(ui, |ui| {
                            ui.set_min_width(ui.available_width());
                            ui.horizontal(|ui| {
                                egui::Frame::none()
                                    .fill(BG_ELEVATED)
                                    .rounding(Rounding::same(7.0))
                                    .stroke(Stroke::new(1.0, BORDER_SUBTLE))
                                    .inner_margin(egui::Margin::same(8.0))
                                    .show(ui, |ui| {
                                        draw_nav_icon(ui, Tab::Completed, 16.0, TEXT_MUTED);
                                    });
                                ui.add_space(10.0);
                                ui.vertical(|ui| {
                                    ui.label(
                                        RichText::new("No recent downloads")
                                            .size(13.0)
                                            .strong()
                                            .color(TEXT_PRIMARY),
                                    );
                                    ui.label(
                                        RichText::new(
                                            "Completed VODs and clips will appear here with quick folder access.",
                                        )
                                        .size(12.0)
                                        .color(TEXT_MUTED),
                                    );
                                });
                            });
                        });
                } else {
                    for item in self.completed_downloads.iter().take(5) {
                        self.render_history_card(ui, item);
                        ui.add_space(6.0);
                    }
                }
            });

        if bulk_start {
            self.start_all_queued();
        }
        if bulk_cancel {
            self.cancel_all_queued();
        }
    }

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
            .stroke(Stroke::new(1.0, BORDER_SUBTLE))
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

    pub(crate) fn render_completed_tab(&self, ui: &mut egui::Ui) {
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
            }
        });
        ui.add_space(10.0);

        if self.completed_downloads.is_empty() {
            egui::Frame::none()
                .fill(BG_SURFACE)
                .rounding(Rounding::same(RADIUS_CARD))
                .stroke(Stroke::new(1.0, BORDER_SUBTLE))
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
                        self.render_history_card(ui, item);
                        ui.add_space(8.0);
                    }
                });
        }
    }

    pub(crate) fn render_channels_tab(&mut self, ui: &mut egui::Ui) {
        let mut config_dirty = false;
        let mut follow = false;
        let mut check_now = false;
        let mut remove: Option<usize> = None;
        let mut toggle: Option<(usize, bool)> = None;

        egui::ScrollArea::vertical()
            .id_salt("channels_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("Channel Auto-Archive")
                            .size(17.0)
                            .strong()
                            .color(TEXT_PRIMARY),
                    );
                    ui.label(
                        RichText::new("client-side watcher")
                            .size(12.0)
                            .family(FontFamily::Monospace)
                            .color(TEXT_MUTED),
                    );
                });
                ui.add_space(4.0);
                ui.label(
                    RichText::new(
                        "Follow Kick channels. On first check 5KD seeds existing uploads; new VODs and clips auto-queue.",
                    )
                    .size(12.5)
                    .color(TEXT_MUTED),
                );
                ui.add_space(12.0);

                egui::Frame::none()
                    .fill(BG_SURFACE)
                    .rounding(Rounding::same(RADIUS_CARD))
                    .stroke(Stroke::new(1.0, BORDER_SUBTLE))
                    .inner_margin(egui::Margin::same(16.0))
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        if ui
                            .checkbox(
                                &mut self.auto_archive_enabled,
                                RichText::new("Auto-archive new uploads")
                                    .size(13.0)
                                    .color(TEXT_PRIMARY),
                            )
                            .changed()
                        {
                            config_dirty = true;
                        }
                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("Poll every")
                                    .size(12.0)
                                    .color(TEXT_MUTED),
                            );
                            for minutes in [2u64, 5, 15, 30] {
                                let selected = self.channel_poll_seconds == minutes * 60;
                                if ui
                                    .selectable_label(
                                        selected,
                                        RichText::new(format!("{}m", minutes))
                                            .size(12.0)
                                            .color(if selected { ACCENT_GREEN } else { TEXT_MUTED }),
                                    )
                                    .clicked()
                                {
                                    self.channel_poll_seconds = minutes * 60;
                                    config_dirty = true;
                                }
                            }
                        });
                    });

                ui.add_space(10.0);
                egui::Frame::none()
                    .fill(BG_SURFACE)
                    .rounding(Rounding::same(RADIUS_CARD))
                    .stroke(Stroke::new(1.0, BORDER_SUBTLE))
                    .inner_margin(egui::Margin::same(16.0))
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        ui.horizontal(|ui| {
                            let follow_w = 84.0;
                            let spacing = ui.spacing().item_spacing.x;
                            let input_w =
                                (ui.available_width() - follow_w - spacing).max(120.0);
                            let response = ui.add(
                                egui::TextEdit::singleline(&mut self.channel_input)
                                    .hint_text("Channel name or kick.com URL...")
                                    .frame(false)
                                    .font(FontId::proportional(14.0))
                                    .desired_width(input_w)
                                    .min_size(Vec2::new(input_w, 32.0))
                                    .vertical_align(egui::Align::Center),
                            );
                            if response.lost_focus()
                                && ui.input(|i| i.key_pressed(egui::Key::Enter))
                            {
                                follow = true;
                            }
                            if ui
                                .add(styled_secondary_btn(
                                    "Follow",
                                    ACCENT_GREEN,
                                    BORDER_HOVER,
                                    Vec2::new(follow_w, 32.0),
                                ))
                                .clicked()
                            {
                                follow = true;
                            }
                        });
                    });

                ui.add_space(14.0);
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!("Followed · {}", self.channels_state.channels.len()))
                            .size(13.0)
                            .strong()
                            .color(TEXT_PRIMARY),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let check_label = if self.channel_poll_inflight {
                            "Checking..."
                        } else {
                            "Check now"
                        };
                        if ui
                            .add_enabled(
                                !self.channel_poll_inflight,
                                styled_secondary_btn(
                                    check_label,
                                    ACCENT_GREEN,
                                    BORDER_HOVER,
                                    Vec2::new(104.0, 28.0),
                                ),
                            )
                            .clicked()
                        {
                            check_now = true;
                        }
                    });
                });
                ui.add_space(8.0);

                if self.channels_state.channels.is_empty() {
                    egui::Frame::none()
                        .fill(BG_SURFACE)
                        .rounding(Rounding::same(RADIUS_CARD))
                        .stroke(Stroke::new(1.0, BORDER_SUBTLE))
                        .inner_margin(egui::Margin::same(18.0))
                        .show(ui, |ui| {
                            ui.set_min_width(ui.available_width());
                            ui.label(
                                RichText::new("No channels followed yet.")
                                    .size(13.0)
                                    .color(TEXT_MUTED),
                            );
                        });
                } else {
                    for index in 0..self.channels_state.channels.len() {
                        let channel = &self.channels_state.channels[index];
                        egui::Frame::none()
                            .fill(BG_SURFACE)
                            .rounding(Rounding::same(RADIUS_CARD))
                            .stroke(Stroke::new(1.0, BORDER_SUBTLE))
                            .inner_margin(egui::Margin::symmetric(16.0, 10.0))
                            .show(ui, |ui| {
                                ui.set_min_width(ui.available_width());
                                ui.horizontal(|ui| {
                                    let mut enabled = channel.enabled;
                                    if ui.checkbox(&mut enabled, "").changed() {
                                        toggle = Some((index, enabled));
                                    }
                                    ui.vertical(|ui| {
                                        ui.label(
                                            RichText::new(if channel.display_name.is_empty() {
                                                &channel.slug
                                            } else {
                                                &channel.display_name
                                            })
                                                .size(14.0)
                                                .strong()
                                                .color(if channel.enabled {
                                                    TEXT_PRIMARY
                                                } else {
                                                    TEXT_MUTED
                                                }),
                                        );
                                        ui.label(
                                            RichText::new(format!(
                                                "{} · {} seen",
                                                last_checked_label(channel.last_checked),
                                                channel.seen_ids.len()
                                            ))
                                            .size(11.5)
                                            .family(FontFamily::Monospace)
                                            .color(TEXT_MUTED),
                                        );
                                    });
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            if ui
                                                .add(styled_secondary_btn(
                                                    "Remove",
                                                    STATUS_FAILED,
                                                    BORDER_HOVER,
                                                    Vec2::new(76.0, 26.0),
                                                ))
                                                .clicked()
                                            {
                                                remove = Some(index);
                                            }
                                        },
                                    );
                                });
                            });
                        ui.add_space(6.0);
                    }
                }
            });

        if let Some((index, enabled)) = toggle {
            if let Some(channel) = self.channels_state.channels.get_mut(index) {
                channel.enabled = enabled;
            }
            self.save_channels_state();
        }
        if let Some(index) = remove {
            if index < self.channels_state.channels.len() {
                let removed = self.channels_state.channels.remove(index);
                self.push_log(format!("[channels] Unfollowed '{}'.", removed.slug));
                self.save_channels_state();
            }
        }
        if follow {
            let value = self.channel_input.clone();
            self.follow_channel(&value);
            self.channel_input.clear();
        }
        if check_now {
            self.last_channel_poll = None;
            self.start_channel_poll();
        }
        if config_dirty {
            self.persist_config();
        }
    }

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
                    .stroke(Stroke::new(1.0, BORDER_SUBTLE))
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
                                                    1.0,
                                                    Color32::from_rgb(38, 255, 39),
                                                );
                                                let install_btn = egui::Button::new(
                                                    RichText::new("Update & Restart")
                                                        .size(12.5)
                                                        .strong()
                                                        .color(Color32::BLACK),
                                                )
                                                .fill(ACCENT_GREEN)
                                                .stroke(Stroke::new(1.0, ACCENT_GREEN))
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
                    .stroke(Stroke::new(1.0, BORDER_SUBTLE))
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
                    .stroke(Stroke::new(1.0, BORDER_SUBTLE))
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
                    .stroke(Stroke::new(1.0, BORDER_SUBTLE))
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
