use super::super::widgets::{
    draw_nav_icon, draw_progress_row, draw_progress_row_colored, styled_secondary_btn,
};
use super::FiveKdApp;
use crate::config::{ContainerExt, Resolution};
use crate::deps::BootstrapPhase;
use crate::extract::looks_like_supported_preview_url;
use crate::model::{
    DownloadStatus, Tab, TrimHandle, VodPreviewState, ACCENT_GREEN, ACCENT_TINT, BG_ELEVATED,
    BG_SURFACE, BORDER_HOVER, BORDER_SUBTLE, RADIUS_CARD, STATUS_CANCELED, STATUS_FAILED,
    TEXT_MUTED, TEXT_PRIMARY,
};
use crate::process::read_clipboard_text;
use eframe::egui::{self, Color32, FontFamily, FontId, RichText, Rounding, Stroke, Vec2};
use std::path::Path;
use std::time::{Duration, Instant};

impl FiveKdApp {
    pub(crate) fn render_dependency_banner(&mut self, ui: &mut egui::Ui) {
        let phase = self.dependency_phase.clone();
        match phase {
            BootstrapPhase::Unknown | BootstrapPhase::Ready { .. } => {}
            BootstrapPhase::Checking => {
                egui::Frame::none()
                    .fill(BG_SURFACE)
                    .rounding(Rounding::same(RADIUS_CARD))
                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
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
                    .stroke(Stroke::new(1.0_f32, ACCENT_GREEN))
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
                    .stroke(Stroke::new(1.0_f32, STATUS_FAILED))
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
            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
            .inner_margin(egui::Margin::symmetric(14.0, 10.0))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());

                // Row 1: Primary URL Bar [Input | Paste | Download]
                ui.horizontal(|ui| {
                    let paste_w = 72.0;
                    let dl_w = 104.0;
                    let spacing = ui.spacing().item_spacing.x;
                    let input_w =
                        (ui.available_width() - paste_w - dl_w - spacing * 2.0).max(100.0);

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
                                    Stroke::new(1.0_f32, Color32::from_rgb(38, 255, 39));
                                w.active.bg_fill = Color32::from_rgb(0, 200, 1);
                                w.active.weak_bg_fill = Color32::from_rgb(0, 200, 1);
                                w.active.bg_stroke = Stroke::new(1.0_f32, Color32::from_rgb(0, 200, 1));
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
                                if can_download { 1.5 } else { 1.0_f32 },
                                if can_download {
                                    Color32::from_rgb(130, 255, 131)
                                } else {
                                    BORDER_SUBTLE
                                },
                            ))
                            .rounding(Rounding::same(8.0))
                            .min_size(Vec2::new(dl_w, 34.0));

                            let resp = ui.add_enabled(can_download, dl_btn).on_disabled_hover_text(
                                if !folder_selected {
                                    "Choose an output folder below before downloading"
                                } else {
                                    "Paste a Kick VOD or clip URL to download"
                                },
                            );
                            if can_download {
                                ui.painter().rect_stroke(
                                    resp.rect.expand(2.0),
                                    Rounding::same(10.0),
                                    Stroke::new(
                                        1.5_f32,
                                        Color32::from_rgba_unmultiplied(0, 231, 1, 70),
                                    ),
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
                let (sep1, _) = ui.allocate_exact_size(
                    Vec2::new(ui.available_width(), 1.0),
                    egui::Sense::hover(),
                );
                ui.painter().hline(
                    sep1.x_range(),
                    sep1.center().y,
                    Stroke::new(1.0_f32, BORDER_SUBTLE),
                );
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
                                    Stroke::new(1.0_f32, ACCENT_GREEN)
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
                            1.0_f32,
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
                let (sep2, _) = ui.allocate_exact_size(
                    Vec2::new(ui.available_width(), 1.0),
                    egui::Sense::hover(),
                );
                ui.painter().hline(
                    sep2.x_range(),
                    sep2.center().y,
                    Stroke::new(1.0_f32, BORDER_SUBTLE),
                );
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
        let mut retry_target: Option<usize> = None;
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
                        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                        .inner_margin(egui::Margin::symmetric(16.0, 14.0))
                        .show(ui, |ui| {
                            ui.set_min_width(ui.available_width());
                            ui.horizontal(|ui| {
                                egui::Frame::none()
                                    .fill(BG_ELEVATED)
                                    .rounding(Rounding::same(7.0))
                                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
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
                            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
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
                        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                        .inner_margin(egui::Margin::symmetric(16.0, 14.0))
                        .show(ui, |ui| {
                            ui.set_min_width(ui.available_width());
                            ui.horizontal(|ui| {
                                egui::Frame::none()
                                    .fill(BG_ELEVATED)
                                    .rounding(Rounding::same(7.0))
                                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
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
                        if self.render_history_card(ui, item) {
                            retry_target = Some(item.id);
                        }
                        ui.add_space(6.0);
                    }
                }
            });

        if let Some(id) = retry_target {
            self.retry_failed_download(id);
        }
        if bulk_start {
            self.start_all_queued();
        }
        if bulk_cancel {
            self.cancel_all_queued();
        }
    }
}
