use super::super::widgets::styled_secondary_btn;
use super::FiveKdApp;
use crate::model::{
    ACCENT_GREEN, BG_SURFACE, BORDER_HOVER, BORDER_SUBTLE, RADIUS_CARD, STATUS_FAILED, TEXT_MUTED,
    TEXT_PRIMARY,
};
use eframe::egui::{self, FontFamily, FontId, RichText, Rounding, Stroke, Vec2};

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
                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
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
                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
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
                        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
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
                            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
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
}
