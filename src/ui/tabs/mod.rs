mod about;
mod channels;
mod completed;
mod downloads;
mod terminal;

use super::widgets::{draw_brand_mark, draw_nav_icon, styled_secondary_btn};
use super::FiveKdApp;
use crate::model::{
    Tab, UpdateState, ACCENT_GREEN, ACCENT_TINT, BG_CANVAS, BG_ELEVATED, BG_SURFACE, BORDER_HOVER,
    BORDER_SUBTLE, RADIUS_CARD, TEXT_MUTED, TEXT_PRIMARY,
};
use eframe::egui::{self, Color32, FontFamily, RichText, Rounding, Sense, Stroke, Vec2};

impl FiveKdApp {
    pub(crate) fn render_sidebar(&mut self, ctx: &egui::Context) {
        egui::SidePanel::left("sidebar")
            .resizable(false)
            .exact_width(220.0)
            .frame(
                egui::Frame::none()
                    .fill(BG_CANVAS)
                    .inner_margin(egui::Margin::symmetric(14.0, 18.0))
                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE)),
            )
            .show(ctx, |ui| {
                // Header Brand Block (single source of branding — no redundant top bar)
                ui.horizontal(|ui| {
                    draw_brand_mark(ui, 32.0);
                    ui.add_space(4.0);
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 1.0;
                        ui.label(RichText::new("5KD").size(17.5).strong().color(TEXT_PRIMARY));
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
                    let fg = if is_selected {
                        ACCENT_GREEN
                    } else {
                        TEXT_MUTED
                    };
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
                            Stroke::new(2.5_f32, ACCENT_GREEN),
                        );
                    } else if interact.hovered() {
                        ui.painter().vline(
                            btn_res.response.rect.left(),
                            btn_res.response.rect.y_range(),
                            Stroke::new(2.0_f32, BORDER_HOVER),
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
                        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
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
                                        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                                        .rounding(Rounding::same(5.0))
                                        .min_size(Vec2::new(24.0, 22.0));

                                        if ui
                                            .add_enabled(self.zoom_percent < 150, zoom_in)
                                            .clicked()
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
                                        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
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
                    .stroke(Stroke::new(1.0_f32, ACCENT_GREEN))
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
                                    .stroke(Stroke::new(1.0_f32, ACCENT_GREEN))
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
}
