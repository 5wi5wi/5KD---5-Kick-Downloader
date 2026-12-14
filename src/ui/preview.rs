use eframe::egui::{
    self, Color32, FontFamily, FontId, Pos2, Rect, RichText, Rounding, Sense, Shape, Stroke, Vec2,
};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::deps;
use crate::extract::{extract_kick_vod, looks_like_supported_preview_url, sanitize_filename};
use crate::hls::probe_hls_variants_for_preview;
use crate::model::{
    ExtractedVodMeta, TrimHandle, VodPreviewData, VodPreviewState, WorkerEvent, ACCENT_GREEN, BG_ELEVATED,
    BG_SURFACE, BORDER_HOVER, BORDER_SUBTLE, STATUS_CANCELED, TEXT_MUTED, TEXT_PRIMARY,
};
use crate::probe::{
    compute_effective_slice_secs, estimate_download_size_bytes, fetch_seek_preview_frame,
    fetch_thumbnail_color_image, format_hms_input, format_secs_hms, format_trim_hms_parts,
    format_trim_precise, format_with_commas, parse_hms_to_secs, probe_with_ffprobe,
    seek_frame_bucket_key,
};
use crate::process::{kill_process_by_pid, spawn_worker};
use crate::updater::format_bytes;

use super::widgets::styled_secondary_btn;
use super::FiveKdApp;

const PREVIEW_CACHE_CAP: usize = 16;
const PREVIEW_CACHE_TTL: Duration = Duration::from_secs(600);

pub(crate) use crate::queue::normalize_url as normalize_preview_url;

fn put_capped<T>(
    entries: &mut Vec<(String, Instant, T)>,
    key: String,
    value: T,
) {
    entries.retain(|(existing, _, _)| existing != &key);
    entries.insert(0, (key, Instant::now(), value));
    entries.truncate(PREVIEW_CACHE_CAP);
}

#[derive(Default)]
pub(crate) struct PreviewCache {
    entries: Vec<(String, Instant, VodPreviewData)>,
}

impl PreviewCache {
    fn get(&mut self, raw: &str) -> Option<&VodPreviewData> {
        let key = normalize_preview_url(raw);
        let index = self.entries.iter().position(|(existing, _, _)| existing == &key)?;
        if self.entries[index].1.elapsed() > PREVIEW_CACHE_TTL {
            self.entries.remove(index);
            return None;
        }
        Some(&self.entries[index].2)
    }

    pub(crate) fn put(&mut self, raw: &str, data: VodPreviewData) {
        put_capped(&mut self.entries, normalize_preview_url(raw), data);
    }

    fn remove(&mut self, raw: &str) {
        let key = normalize_preview_url(raw);
        self.entries
            .retain(|(existing, _, _)| existing != &key);
    }
}

impl FiveKdApp {
    pub(crate) fn cancel_inflight_seek_frame(&mut self) {
        self.trim_frame_cancel.store(true, Ordering::SeqCst);
        if let Ok(mut guard) = self.trim_frame_pid.lock() {
            if let Some(pid) = guard.take() {
                kill_process_by_pid(pid);
            }
        }
        self.trim_frame_cancel = Arc::new(AtomicBool::new(false));
        self.trim_frame_pid = Arc::new(Mutex::new(None));
        self.trim_frame_loading = false;
    }

    pub(crate) fn reset_trim_preview_state(&mut self) {
        self.trim_frame_req_id = self.trim_frame_req_id.wrapping_add(1);
        self.cancel_inflight_seek_frame();
        self.trim_active_handle = TrimHandle::Start;
        self.trim_dragging = None;
        self.trim_preview_target_secs = None;
        self.trim_preview_until = None;
        self.trim_frame_pending = None;
        self.trim_frame_cache.clear();
        self.trim_last_displayed_frame = None;
    }

    pub(crate) fn resolve_trim_bounds(&self, duration: f64) -> (f64, f64) {
        let dur = duration.max(0.1);
        let min_gap = if dur > 2.0 { 1.0 } else { (dur * 0.1).max(0.1) };
        let start_s = parse_hms_to_secs(&self.start_time)
            .unwrap_or(0.0)
            .clamp(0.0, (dur - min_gap).max(0.0));
        let end_s = parse_hms_to_secs(&self.end_time)
            .unwrap_or(dur)
            .clamp((start_s + min_gap).min(dur), dur);
        (start_s, end_s)
    }

    pub(crate) fn apply_trim_bounds(&mut self, start_secs: f64, end_secs: f64, duration: f64) {
        let dur = duration.max(0.1);
        let min_gap = if dur > 2.0 { 1.0 } else { (dur * 0.1).max(0.1) };
        let s = start_secs.clamp(0.0, (dur - min_gap).max(0.0));
        let e = end_secs.clamp((s + min_gap).min(dur), dur);

        if s <= 0.05 {
            self.start_time.clear();
        } else {
            self.start_time = format_hms_input(s);
        }

        if (dur - e) <= 0.05 {
            self.end_time.clear();
        } else {
            self.end_time = format_hms_input(e);
        }
    }

    pub(crate) fn nudge_trim_handle(&mut self, delta_secs: f64, duration: f64, ctx: &egui::Context) {
        let dur = duration.max(0.1);
        let min_gap = if dur > 2.0 { 1.0 } else { (dur * 0.1).max(0.1) };
        let (mut start_s, mut end_s) = self.resolve_trim_bounds(dur);
        let target_s = match self.trim_active_handle {
            TrimHandle::Start => {
                start_s = (start_s + delta_secs).clamp(0.0, (end_s - min_gap).max(0.0));
                start_s
            }
            TrimHandle::End => {
                end_s = (end_s + delta_secs).clamp((start_s + min_gap).min(dur), dur);
                end_s
            }
        };
        self.apply_trim_bounds(start_s, end_s, dur);
        self.trim_preview_target_secs = Some(target_s);
        self.trim_preview_until = Some(Instant::now() + Duration::from_millis(2000));
        self.schedule_seek_frame_preview(target_s, dur, false, ctx);
        ctx.request_repaint_after(Duration::from_millis(2050));
    }

    pub(crate) fn lookup_cached_frame(
        &self,
        target_secs: f64,
        duration: f64,
    ) -> Option<egui::TextureHandle> {
        let bucket = seek_frame_bucket_key(target_secs, duration);
        self.trim_frame_cache
            .iter()
            .find(|c| c.bucket_key == bucket)
            .map(|c| c.texture.clone())
    }

    pub(crate) fn schedule_seek_frame_preview(
        &mut self,
        target_secs: f64,
        duration: f64,
        immediate: bool,
        ctx: &egui::Context,
    ) {
        self.trim_preview_target_secs = Some(target_secs);
        if let Some(tex) = self.lookup_cached_frame(target_secs, duration) {
            self.trim_last_displayed_frame = Some(tex);
            self.trim_frame_pending = None;
            self.trim_frame_loading = false;
            return;
        }
        if immediate {
            self.spawn_seek_frame_fetch(target_secs, duration);
        } else {
            self.trim_frame_pending = Some((target_secs, Instant::now()));
            ctx.request_repaint_after(Duration::from_millis(145));
        }
    }

    pub(crate) fn spawn_seek_frame_fetch(&mut self, target_secs: f64, duration: f64) {
        if deps::resolve_tool(deps::Tool::Ffmpeg).is_none() {
            // Seek frames need ffmpeg; leave the trim preview empty until tools are ready.
            return;
        }
        let (m3u8_url, preview_stream_url, preview_segments, duration_secs) =
            match &self.preview_state {
                VodPreviewState::Ready(data) => (
                    data.meta.m3u8_url.clone(),
                    data.meta.preview_stream_url.clone(),
                    Arc::clone(&data.meta.preview_segments),
                    data.meta.duration_secs.or(Some(duration)),
                ),
                _ => return,
            };

        let bucket_key = seek_frame_bucket_key(target_secs, duration);
        if let Some(tex) = self.lookup_cached_frame(target_secs, duration) {
            self.trim_last_displayed_frame = Some(tex);
            self.trim_frame_pending = None;
            self.trim_frame_loading = false;
            return;
        }

        self.cancel_inflight_seek_frame();
        self.trim_frame_req_id = self.trim_frame_req_id.wrapping_add(1);
        let frame_req_id = self.trim_frame_req_id;
        let preview_req_id = self.preview_request_id;
        self.trim_frame_pending = None;
        self.trim_frame_loading = true;

        let cancel_flag = Arc::clone(&self.trim_frame_cancel);
        let pid_slot = Arc::clone(&self.trim_frame_pid);
        let tx = self.tx.clone();
        let notifier = self.notifier.clone();
        let tx_worker = tx.clone();
        let notifier_worker = notifier.clone();

        spawn_worker("seek-frame", tx, notifier, move || {
            let img = fetch_seek_preview_frame(
                &m3u8_url,
                preview_stream_url.as_deref(),
                &preview_segments,
                duration_secs,
                target_secs,
                &cancel_flag,
                &pid_slot,
            );
            if cancel_flag.load(Ordering::SeqCst) {
                return;
            }
            match img {
                Some(image) => {
                    let _ = tx_worker.send(WorkerEvent::SeekFrameReady {
                        preview_request_id: preview_req_id,
                        frame_request_id: frame_req_id,
                        bucket_key,
                        image,
                    });
                }
                None => {
                    let _ = tx_worker.send(WorkerEvent::SeekFrameFailed {
                        preview_request_id: preview_req_id,
                        frame_request_id: frame_req_id,
                    });
                }
            }
            notifier_worker.wake_immediate();
        });
    }

    pub(crate) fn dismiss_vod_preview(&mut self) {
        self.preview_waiting_for_tools = false;
        self.preview_request_id = self.preview_request_id.wrapping_add(1);
        self.pending_preview_url = None;
        self.preview_state = VodPreviewState::Idle;
        self.reset_trim_preview_state();
    }

    pub(crate) fn trigger_vod_preview(&mut self, raw_url: String) {
        let trimmed = raw_url.trim();
        if looks_like_supported_preview_url(trimmed) {
            if let Some(cached) = self.preview_cache.get(trimmed).cloned() {
                self.preview_request_id = self.preview_request_id.wrapping_add(1);
                self.pending_preview_url = None;
                self.reset_trim_preview_state();
                self.preview_state = VodPreviewState::Ready(cached);
                return;
            }
        }
        self.fetch_vod_preview(raw_url);
    }

    pub(crate) fn refresh_vod_preview(&mut self, raw_url: String) {
        self.preview_cache.remove(&raw_url);
        self.fetch_vod_preview(raw_url);
    }

    fn fetch_vod_preview(&mut self, raw_url: String) {
        let trimmed = raw_url.trim().to_string();
        if !looks_like_supported_preview_url(&trimmed) {
            self.dismiss_vod_preview();
            return;
        }
        // Kick API + HLS preview extraction needs no external tools; only the ffprobe-backed
        // duration fallback and seek-frame extraction do, so keep loading either way.
        let ffprobe_missing = deps::resolve_tool(deps::Tool::Ffprobe).is_none();
        if ffprobe_missing {
            self.preview_waiting_for_tools = true;
            self.start_dependency_bootstrap();
        } else {
            self.preview_waiting_for_tools = false;
        }
        self.preview_request_id = self.preview_request_id.wrapping_add(1);
        let req_id = self.preview_request_id;
        self.pending_preview_url = None;
        self.reset_trim_preview_state();
        self.preview_state = VodPreviewState::Loading {
            url: trimmed.clone(),
        };

        let tx = self.tx.clone();
        let notifier = self.notifier.clone();
        let tx_worker = tx.clone();
        let notifier_worker = notifier.clone();
        spawn_worker("vod-preview", tx, notifier, move || {
            match extract_kick_vod(&trimmed, &tx_worker) {
                Ok(mut meta) => {
                    let probe = probe_hls_variants_for_preview(&meta.m3u8_url);
                    if !probe.variants.is_empty() {
                        meta.variants = probe.variants;
                    }
                    meta.preview_stream_url = probe.preview_stream_url;
                    if !probe.preview_segments.is_empty() {
                        meta.preview_segments = Arc::new(probe.preview_segments);
                    }
                    if meta.duration_secs.is_none() {
                        let fallback_dur = probe.duration_secs.or_else(|| {
                            deps::resolve_tool(deps::Tool::Ffprobe)
                                .is_some()
                                .then(|| probe_with_ffprobe(&meta.m3u8_url).duration_secs)
                                .flatten()
                        });
                        if let Some(d) = fallback_dur {
                            meta.duration_secs = Some(d);
                            meta.duration_formatted = format_secs_hms(d);
                        }
                    }
                    let thumbnail = meta
                        .thumbnail_url
                        .as_deref()
                        .and_then(fetch_thumbnail_color_image);
                    let _ = tx_worker.send(WorkerEvent::VodPreviewReady {
                        request_id: req_id,
                        source_url: trimmed,
                        meta,
                        thumbnail,
                    });
                }
                Err(err) => {
                    let _ = tx_worker.send(WorkerEvent::VodPreviewFailed {
                        request_id: req_id,
                        source_url: trimmed,
                        error: err,
                    });
                }
            }
            notifier_worker.wake_immediate();
        });
    }

    pub(crate) fn render_vod_metadata_panel(&mut self, ui: &mut egui::Ui) {
        enum PanelAction {
            None,
            Dismiss,
            Refresh(String),
        }

        enum PreviewSnapshot {
            Loading(String),
            Error(String, String),
            Ready {
                source_url: String,
                meta: ExtractedVodMeta,
                thumb_id: Option<egui::TextureId>,
            },
        }

        let snapshot = match &self.preview_state {
            VodPreviewState::Idle => return,
            VodPreviewState::Loading { url } => PreviewSnapshot::Loading(url.clone()),
            VodPreviewState::Error { url, message } => {
                PreviewSnapshot::Error(url.clone(), message.clone())
            }
            VodPreviewState::Ready(data) => PreviewSnapshot::Ready {
                source_url: data.source_url.clone(),
                meta: data.meta.clone(),
                thumb_id: data.thumbnail.as_ref().map(|t| t.id()),
            },
        };

        let mut action = PanelAction::None;

        match snapshot {
            PreviewSnapshot::Loading(url_display) => {
                egui::Frame::none()
                    .fill(BG_SURFACE)
                    .rounding(Rounding::same(10.0))
                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                    .inner_margin(egui::Margin::symmetric(14.0, 11.0))
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        ui.horizontal(|ui| {
                            let close_w = 64.0;
                            let left_w = (ui.available_width() - close_w - 10.0).max(120.0);
                            ui.allocate_ui_with_layout(
                                Vec2::new(left_w, 26.0),
                                egui::Layout::left_to_right(egui::Align::Center),
                                |ui| {
                                    ui.set_max_width(left_w);
                                    ui.label(
                                        RichText::new("Fetching VOD metadata...")
                                            .size(12.5)
                                            .strong()
                                            .color(ACCENT_GREEN),
                                    );
                                    ui.label(RichText::new("·").size(12.0).color(TEXT_MUTED));
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(&url_display)
                                                .size(11.5)
                                                .family(FontFamily::Monospace)
                                                .color(TEXT_MUTED),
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
                                        TEXT_MUTED,
                                        BORDER_HOVER,
                                        Vec2::new(close_w, 26.0),
                                    );
                                    if ui.add(cancel_btn).clicked() {
                                        action = PanelAction::Dismiss;
                                    }
                                },
                            );
                        });
                    });
            }
            PreviewSnapshot::Error(retry_url, err_msg) => {
                egui::Frame::none()
                    .fill(BG_SURFACE)
                    .rounding(Rounding::same(10.0))
                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                    .inner_margin(egui::Margin::symmetric(14.0, 11.0))
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        ui.horizontal(|ui| {
                            let right_w = 96.0;
                            let left_w = (ui.available_width() - right_w - 10.0).max(120.0);
                            ui.allocate_ui_with_layout(
                                Vec2::new(left_w, 26.0),
                                egui::Layout::left_to_right(egui::Align::Center),
                                |ui| {
                                    ui.set_max_width(left_w);
                                    ui.label(
                                        RichText::new("Preview unavailable")
                                            .size(12.5)
                                            .strong()
                                            .color(STATUS_CANCELED),
                                    );
                                    ui.label(RichText::new("·").size(12.0).color(TEXT_MUTED));
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(&err_msg)
                                                .size(11.5)
                                                .family(FontFamily::Monospace)
                                                .color(TEXT_MUTED),
                                        )
                                        .truncate(),
                                    );
                                },
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    let close_btn = styled_secondary_btn(
                                        "×",
                                        TEXT_MUTED,
                                        BORDER_HOVER,
                                        Vec2::new(26.0, 26.0),
                                    );
                                    if ui.add(close_btn).on_hover_text("Dismiss").clicked() {
                                        action = PanelAction::Dismiss;
                                    }
                                    let retry_btn = styled_secondary_btn(
                                        "Retry",
                                        TEXT_PRIMARY,
                                        BORDER_HOVER,
                                        Vec2::new(60.0, 26.0),
                                    );
                                    if ui.add(retry_btn).clicked() {
                                        action = PanelAction::Refresh(retry_url.clone());
                                    }
                                },
                            );
                        });
                    });
            }
            PreviewSnapshot::Ready {
                source_url,
                meta,
                thumb_id,
            } => {
                let (effective_secs, is_sliced) = compute_effective_slice_secs(
                    meta.duration_secs,
                    &self.start_time,
                    &self.end_time,
                );
                let est_bytes = estimate_download_size_bytes(
                    &meta,
                    self.resolution,
                    &self.start_time,
                    &self.end_time,
                );
                let fallback_stem = if meta.channel_slug.is_empty() {
                    "Kick_VOD".to_string()
                } else {
                    format!("{}_VOD", meta.channel_slug)
                };
                let save_preview_name = format!(
                    "{}.{}",
                    sanitize_filename(&meta.session_title, &fallback_stem),
                    self.container_ext.as_str()
                );

                egui::Frame::none()
                    .fill(BG_SURFACE)
                    .rounding(Rounding::same(10.0))
                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                    .inner_margin(egui::Margin::symmetric(14.0, 12.0))
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 14.0;

                            // 16:9 Thumbnail Preview (with clean fallback and duration stamp)
                            let thumb_size = Vec2::new(160.0, 90.0);
                            let thumb_rect = if let Some(tid) = thumb_id {
                                let resp = ui.add(
                                    egui::Image::from_texture((tid, thumb_size))
                                        .rounding(Rounding::same(6.0)),
                                );
                                ui.painter().rect_stroke(
                                    resp.rect,
                                    Rounding::same(6.0),
                                    Stroke::new(1.0_f32, BORDER_SUBTLE),
                                );
                                resp.rect
                            } else {
                                let (rect, _) = ui.allocate_exact_size(thumb_size, Sense::hover());
                                let p = ui.painter();
                                p.rect_filled(rect, Rounding::same(6.0), BG_ELEVATED);
                                p.rect_stroke(
                                    rect,
                                    Rounding::same(6.0),
                                    Stroke::new(1.0_f32, BORDER_SUBTLE),
                                );
                                let c = rect.center();
                                p.add(Shape::convex_polygon(
                                    vec![
                                        Pos2::new(c.x - 6.0, c.y - 8.5),
                                        Pos2::new(c.x - 6.0, c.y + 8.5),
                                        Pos2::new(c.x + 8.5, c.y),
                                    ],
                                    TEXT_MUTED,
                                    Stroke::NONE,
                                ));
                                rect
                            };

                            if meta.duration_secs.is_some() {
                                let galley = ui.painter().layout_no_wrap(
                                    meta.duration_formatted.clone(),
                                    FontId::monospace(10.5),
                                    TEXT_PRIMARY,
                                );
                                let badge_size = galley.size() + Vec2::new(10.0, 4.0);
                                let badge_rect = Rect::from_min_size(
                                    Pos2::new(
                                        thumb_rect.right() - badge_size.x - 5.0,
                                        thumb_rect.bottom() - badge_size.y - 5.0,
                                    ),
                                    badge_size,
                                );
                                ui.painter().rect_filled(
                                    badge_rect,
                                    Rounding::same(4.0),
                                    Color32::from_rgba_unmultiplied(0, 0, 0, 215),
                                );
                                ui.painter().galley(
                                    badge_rect.min + Vec2::new(5.0, 2.0),
                                    galley,
                                    TEXT_PRIMARY,
                                );
                            }

                            // Right Metadata Column (Zero-Pill clean typographic hierarchy)
                            let info_w = (ui.available_width()).max(160.0);
                            ui.allocate_ui_with_layout(
                                Vec2::new(info_w, thumb_size.y),
                                egui::Layout::top_down(egui::Align::Min),
                                |ui| {
                                    ui.set_max_width(info_w);
                                    ui.spacing_mut().item_spacing.y = 4.0;

                                    // Row 1: Title + Refresh / Dismiss actions
                                    ui.horizontal(|ui| {
                                        let actions_w = 96.0;
                                        let title_w = (ui.available_width() - actions_w).max(80.0);
                                        ui.allocate_ui_with_layout(
                                            Vec2::new(title_w, 22.0),
                                            egui::Layout::left_to_right(egui::Align::Center),
                                            |ui| {
                                                ui.set_max_width(title_w);
                                                ui.add(
                                                    egui::Label::new(
                                                        RichText::new(&meta.session_title)
                                                            .size(14.0)
                                                            .strong()
                                                            .color(TEXT_PRIMARY),
                                                    )
                                                    .truncate(),
                                                )
                                                .on_hover_text(&meta.session_title);
                                            },
                                        );
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                let close_btn = styled_secondary_btn(
                                                    "×",
                                                    TEXT_MUTED,
                                                    BORDER_HOVER,
                                                    Vec2::new(24.0, 22.0),
                                                );
                                                if ui
                                                    .add(close_btn)
                                                    .on_hover_text("Hide metadata panel")
                                                    .clicked()
                                                {
                                                    action = PanelAction::Dismiss;
                                                }
                                                let refresh_btn = styled_secondary_btn(
                                                    "Refresh",
                                                    TEXT_MUTED,
                                                    BORDER_HOVER,
                                                    Vec2::new(58.0, 22.0),
                                                );
                                                if ui
                                                    .add(refresh_btn)
                                                    .on_hover_text("Re-fetch VOD metadata")
                                                    .clicked()
                                                {
                                                    action =
                                                        PanelAction::Refresh(source_url.clone());
                                                }
                                            },
                                        );
                                    });

                                    // Row 2: Channel · Type · Category · Date · Views (unboxed text)
                                    ui.horizontal_wrapped(|ui| {
                                        ui.spacing_mut().item_spacing.x = 6.0;
                                        ui.label(
                                            RichText::new(&meta.channel_slug)
                                                .size(12.0)
                                                .strong()
                                                .color(ACCENT_GREEN),
                                        );
                                        let kind_label = if meta.is_clip {
                                            "Clip"
                                        } else if meta.source_type == "Direct M3U8 URL" {
                                            "HLS"
                                        } else {
                                            "VOD"
                                        };
                                        ui.label(RichText::new("·").size(12.0).color(TEXT_MUTED));
                                        ui.label(
                                            RichText::new(kind_label)
                                                .size(12.0)
                                                .color(TEXT_PRIMARY),
                                        );
                                        if let Some(ref cat) = meta.category {
                                            ui.label(
                                                RichText::new("·").size(12.0).color(TEXT_MUTED),
                                            );
                                            ui.label(
                                                RichText::new(cat).size(12.0).color(TEXT_MUTED),
                                            );
                                        }
                                        if let Some(ref dt) = meta.published_at {
                                            ui.label(
                                                RichText::new("·").size(12.0).color(TEXT_MUTED),
                                            );
                                            ui.label(
                                                RichText::new(dt)
                                                    .size(11.5)
                                                    .family(FontFamily::Monospace)
                                                    .color(TEXT_MUTED),
                                            );
                                        }
                                        if let Some(v) = meta.views {
                                            ui.label(
                                                RichText::new("·").size(12.0).color(TEXT_MUTED),
                                            );
                                            ui.label(
                                                RichText::new(format!(
                                                    "{} views",
                                                    format_with_commas(v)
                                                ))
                                                .size(11.5)
                                                .family(FontFamily::Monospace)
                                                .color(TEXT_MUTED),
                                            );
                                        }
                                    });

                                    // Row 3: Duration/Slice · Available Qualities · Est. Size
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = 6.0;
                                        if is_sliced {
                                            if let Some(slice_s) = effective_secs {
                                                ui.label(
                                                    RichText::new(format!(
                                                        "Slice {}",
                                                        format_secs_hms(slice_s)
                                                    ))
                                                    .size(11.5)
                                                    .family(FontFamily::Monospace)
                                                    .strong()
                                                    .color(ACCENT_GREEN),
                                                );
                                                ui.label(
                                                    RichText::new("·").size(11.5).color(TEXT_MUTED),
                                                );
                                            }
                                        } else {
                                            ui.label(
                                                RichText::new(&meta.duration_formatted)
                                                    .size(11.5)
                                                    .family(FontFamily::Monospace)
                                                    .color(TEXT_PRIMARY),
                                            );
                                            ui.label(
                                                RichText::new("·").size(11.5).color(TEXT_MUTED),
                                            );
                                        }

                                        let mut tail_parts: Vec<String> = Vec::new();
                                        if !meta.variants.is_empty() {
                                            let quals: Vec<&str> = meta
                                                .variants
                                                .iter()
                                                .take(5)
                                                .map(|v| v.label.as_str())
                                                .collect();
                                            tail_parts.push(quals.join(" / "));
                                        } else {
                                            tail_parts.push(meta.source_type.clone());
                                        }
                                        if let Some(bytes) = est_bytes {
                                            tail_parts
                                                .push(format!("Est. ~{}", format_bytes(bytes)));
                                        }
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(tail_parts.join(" · "))
                                                    .size(11.5)
                                                    .family(FontFamily::Monospace)
                                                    .color(TEXT_MUTED),
                                            )
                                            .truncate(),
                                        );
                                    });

                                    // Row 4: Live output filename preview
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(format!(
                                                "Saves as: {}",
                                                save_preview_name
                                            ))
                                            .size(11.0)
                                            .family(FontFamily::Monospace)
                                            .color(TEXT_MUTED),
                                        )
                                        .truncate(),
                                    );
                                },
                            );
                        });

                        // Interactive Trim Seek Bar + Frame Preview Popover
                        if let Some(dur) = meta.duration_secs.filter(|&d| d.is_finite() && d > 0.5)
                        {
                            self.render_trim_seek_bar(ui, dur, thumb_id);
                        }
                    });
            }
        }

        match action {
            PanelAction::None => {}
            PanelAction::Dismiss => self.dismiss_vod_preview(),
            PanelAction::Refresh(u) => self.refresh_vod_preview(u),
        }

        ui.add_space(12.0);
    }

    fn render_trim_seek_bar(
        &mut self,
        ui: &mut egui::Ui,
        duration: f64,
        fallback_thumb: Option<egui::TextureId>,
    ) {
        let dur = duration.max(0.5);
        let min_gap = if dur > 2.0 { 1.0 } else { (dur * 0.1).max(0.1) };
        let (mut start_s, mut end_s) = self.resolve_trim_bounds(dur);

        // Subtle horizontal hairline divider
        ui.add_space(10.0);
        let (div_rect, _) =
            ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), Sense::hover());
        ui.painter().hline(
            div_rect.x_range(),
            div_rect.center().y,
            Stroke::new(1.0_f32, BORDER_SUBTLE),
        );
        ui.add_space(10.0);

        // Keyboard ArrowLeft / ArrowRight precision nudging when no text input has focus
        if !ui.ctx().wants_keyboard_input() {
            let (left_pressed, right_pressed, shift, alt) = ui.input(|i| {
                (
                    i.key_pressed(egui::Key::ArrowLeft),
                    i.key_pressed(egui::Key::ArrowRight),
                    i.modifiers.shift,
                    i.modifiers.alt,
                )
            });
            if left_pressed || right_pressed {
                let base_step = if alt {
                    0.25
                } else if shift {
                    if dur < 120.0 { 5.0 } else { 10.0 }
                } else if dur < 60.0 {
                    0.5
                } else {
                    1.0
                };
                let delta = if left_pressed { -base_step } else { base_step };
                self.nudge_trim_handle(delta, dur, ui.ctx());
                let updated = self.resolve_trim_bounds(dur);
                start_s = updated.0;
                end_s = updated.1;
            }
        }

        // Row 1: "Trim" header on left, linked Start -> End timecode boxes on right
        let mut clicked_pill: Option<TrimHandle> = None;
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("Trim")
                    .size(14.5)
                    .strong()
                    .color(TEXT_PRIMARY),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let draw_time_pill = |ui: &mut egui::Ui, secs: f64, is_active: bool| -> egui::Response {
                    let (hh, mm, ss) = format_trim_hms_parts(secs);
                    let border = if is_active { ACCENT_GREEN } else { BORDER_SUBTLE };
                    let mut job = egui::text::LayoutJob::default();
                    let num_fmt = egui::TextFormat {
                        font_id: FontId::monospace(12.5),
                        color: TEXT_PRIMARY,
                        ..Default::default()
                    };
                    let sep_fmt = egui::TextFormat {
                        font_id: FontId::monospace(12.0),
                        color: TEXT_MUTED,
                        ..Default::default()
                    };
                    job.append(&hh, 0.0, num_fmt.clone());
                    job.append(" : ", 0.0, sep_fmt.clone());
                    job.append(&mm, 0.0, num_fmt.clone());
                    job.append(" : ", 0.0, sep_fmt);
                    job.append(&ss, 0.0, num_fmt);

                    let frame_resp = egui::Frame::none()
                        .fill(BG_ELEVATED)
                        .rounding(Rounding::same(8.0))
                        .stroke(Stroke::new(1.0_f32, border))
                        .inner_margin(egui::Margin::symmetric(10.0, 5.0))
                        .show(ui, |ui| {
                            ui.add(egui::Label::new(job).selectable(false));
                        })
                        .response
                        .interact(Sense::click());
                    if frame_resp.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    frame_resp
                };

                if draw_time_pill(ui, end_s, self.trim_active_handle == TrimHandle::End)
                    .on_hover_text("Select End handle (use ← → to nudge)")
                    .clicked()
                {
                    clicked_pill = Some(TrimHandle::End);
                }

                ui.label(
                    RichText::new("→")
                        .size(13.0)
                        .family(FontFamily::Monospace)
                        .color(TEXT_MUTED),
                );

                if draw_time_pill(ui, start_s, self.trim_active_handle == TrimHandle::Start)
                    .on_hover_text("Select Start handle (use ← → to nudge)")
                    .clicked()
                {
                    clicked_pill = Some(TrimHandle::Start);
                }
            });
        });

        if let Some(handle) = clicked_pill {
            self.trim_active_handle = handle;
            let t = if handle == TrimHandle::Start { start_s } else { end_s };
            self.trim_preview_until = Some(Instant::now() + Duration::from_millis(2200));
            self.schedule_seek_frame_preview(t, dur, true, ui.ctx());
            ui.ctx().request_repaint_after(Duration::from_millis(2250));
        }

        ui.add_space(10.0);

        // Row 2: Dual-handle green range seek track
        let track_total_h = 26.0;
        let track_bar_h = 16.0;
        let handle_r = 10.5_f32;
        let (bar_rect, bar_resp) = ui.allocate_exact_size(
            Vec2::new(ui.available_width(), track_total_h),
            Sense::click_and_drag(),
        );
        bar_resp.widget_info(|| {
            egui::WidgetInfo::labeled(
                egui::WidgetType::Slider,
                ui.is_enabled(),
                "Trim time range",
            )
        });

        let cy = bar_rect.center().y;
        let usable_left = bar_rect.left() + handle_r;
        let usable_right = (bar_rect.right() - handle_r).max(usable_left + 1.0);
        let usable_w = usable_right - usable_left;

        let secs_to_x = |s: f64| -> f32 {
            let frac = (s / dur).clamp(0.0, 1.0) as f32;
            usable_left + frac * usable_w
        };
        let x_to_secs = |x: f32| -> f64 {
            let frac = ((x - usable_left) / usable_w).clamp(0.0, 1.0) as f64;
            frac * dur
        };

        let mut hover_preview: Option<(f64, f32)> = None;

        // Pointer drag / click interaction
        if bar_resp.drag_started() || (bar_resp.clicked() && self.trim_dragging.is_none()) {
            if let Some(pos) = bar_resp.interact_pointer_pos() {
                let start_x = secs_to_x(start_s);
                let end_x = secs_to_x(end_s);
                let dist_start = (pos.x - start_x).abs();
                let dist_end = (pos.x - end_x).abs();
                let chosen = if dist_start <= dist_end {
                    TrimHandle::Start
                } else {
                    TrimHandle::End
                };
                self.trim_active_handle = chosen;
                let target_s = x_to_secs(pos.x);
                match chosen {
                    TrimHandle::Start => {
                        start_s = target_s.clamp(0.0, (end_s - min_gap).max(0.0));
                    }
                    TrimHandle::End => {
                        end_s = target_s.clamp((start_s + min_gap).min(dur), dur);
                    }
                }
                self.apply_trim_bounds(start_s, end_s, dur);
                let landed = if chosen == TrimHandle::Start { start_s } else { end_s };
                if bar_resp.drag_started() {
                    self.trim_dragging = Some(chosen);
                    self.schedule_seek_frame_preview(landed, dur, false, ui.ctx());
                } else {
                    self.trim_preview_until = Some(Instant::now() + Duration::from_millis(2000));
                    self.schedule_seek_frame_preview(landed, dur, true, ui.ctx());
                    ui.ctx().request_repaint_after(Duration::from_millis(2050));
                }
            }
        } else if bar_resp.dragged() {
            if let (Some(handle), Some(pos)) = (self.trim_dragging, bar_resp.interact_pointer_pos())
            {
                let target_s = x_to_secs(pos.x);
                match handle {
                    TrimHandle::Start => {
                        start_s = target_s.clamp(0.0, (end_s - min_gap).max(0.0));
                    }
                    TrimHandle::End => {
                        end_s = target_s.clamp((start_s + min_gap).min(dur), dur);
                    }
                }
                self.apply_trim_bounds(start_s, end_s, dur);
                let landed = if handle == TrimHandle::Start { start_s } else { end_s };
                self.schedule_seek_frame_preview(landed, dur, false, ui.ctx());
            }
        }

        if bar_resp.drag_stopped() {
            if let Some(handle) = self.trim_dragging.take() {
                let landed = if handle == TrimHandle::Start { start_s } else { end_s };
                self.trim_preview_until = Some(Instant::now() + Duration::from_millis(1200));
                self.schedule_seek_frame_preview(landed, dur, true, ui.ctx());
                ui.ctx().request_repaint_after(Duration::from_millis(1250));
            }
        }

        if self.trim_dragging.is_some() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
        } else if bar_resp.hovered() {
            if let Some(pos) = bar_resp.hover_pos() {
                let sx = secs_to_x(start_s);
                let ex = secs_to_x(end_s);
                if (pos.x - sx).abs() <= handle_r + 6.0 || (pos.x - ex).abs() <= handle_r + 6.0 {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
                } else {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                let hover_s = x_to_secs(pos.x);
                hover_preview = Some((hover_s, pos.x.clamp(usable_left, usable_right)));
                let prev_bucket = self
                    .trim_preview_target_secs
                    .map(|p| seek_frame_bucket_key(p, dur));
                let cur_bucket = seek_frame_bucket_key(hover_s, dur);
                if prev_bucket != Some(cur_bucket) {
                    self.schedule_seek_frame_preview(hover_s, dur, false, ui.ctx());
                } else {
                    self.trim_preview_target_secs = Some(hover_s);
                }
            }
        }

        // Paint seek track + selected green range + handles
        let painter = ui.painter();
        let pill_rect = Rect::from_min_max(
            Pos2::new(bar_rect.left(), cy - track_bar_h * 0.5),
            Pos2::new(bar_rect.right(), cy + track_bar_h * 0.5),
        );
        painter.rect_filled(
            pill_rect,
            Rounding::same(track_bar_h * 0.5),
            Color32::from_rgb(42, 46, 52),
        );
        painter.rect_stroke(
            pill_rect,
            Rounding::same(track_bar_h * 0.5),
            Stroke::new(1.0_f32, BORDER_HOVER),
        );

        let start_x = secs_to_x(start_s);
        let end_x = secs_to_x(end_s);
        let sel_rect = Rect::from_min_max(
            Pos2::new((start_x - handle_r).max(bar_rect.left()), cy - track_bar_h * 0.5),
            Pos2::new((end_x + handle_r).min(bar_rect.right()), cy + track_bar_h * 0.5),
        );
        painter.rect_filled(sel_rect, Rounding::same(track_bar_h * 0.5), ACCENT_GREEN);

        // Hover hairline cursor when scrubbing over track without dragging
        if self.trim_dragging.is_none() {
            if let Some((_, hx)) = hover_preview {
                painter.vline(
                    hx,
                    egui::Rangef::new(cy - track_bar_h * 0.5 + 1.0, cy + track_bar_h * 0.5 - 1.0),
                    Stroke::new(1.5_f32, Color32::from_rgba_unmultiplied(244, 246, 248, 200)),
                );
            }
        }

        // Draw Start and End circular handles
        for (handle, hx) in [(TrimHandle::Start, start_x), (TrimHandle::End, end_x)] {
            let center = Pos2::new(hx, cy);
            let is_active = self.trim_active_handle == handle;
            let is_dragged = self.trim_dragging == Some(handle);
            let outer_r = if is_dragged { handle_r + 1.0 } else { handle_r };

            painter.circle_filled(center, outer_r, Color32::from_rgb(8, 10, 12));
            if is_active {
                painter.circle_stroke(
                    center,
                    outer_r + 0.75,
                    Stroke::new(1.25_f32, Color32::from_rgba_unmultiplied(244, 246, 248, 140)),
                );
            }
            painter.circle_filled(center, outer_r - 1.6, ACCENT_GREEN);
            painter.circle_filled(center, outer_r - 4.6, Color32::BLACK);
        }

        ui.add_space(6.0);

        // Row 3: Precise timestamps + "Reset selection" on left, "Use [<-] [->] keys for more precision" on right
        let mut do_reset = false;
        let mut nudge_click: Option<f64> = None;
        let click_step = if dur < 60.0 { 0.5 } else { 1.0 };

        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            ui.label(
                RichText::new(format!(
                    "{} → {}",
                    format_trim_precise(start_s),
                    format_trim_precise(end_s)
                ))
                .size(12.0)
                .family(FontFamily::Monospace)
                .color(TEXT_MUTED),
            );

            ui.add_space(4.0);
            let reset_resp = ui.add(
                egui::Label::new(
                    RichText::new("Reset selection")
                        .size(12.0)
                        .strong()
                        .color(ACCENT_GREEN),
                )
                .sense(Sense::click()),
            );
            if reset_resp.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            if reset_resp.clicked() {
                do_reset = true;
            }

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 5.0;
                ui.label(
                    RichText::new("keys for more precision")
                        .size(11.5)
                        .color(TEXT_MUTED),
                );

                let right_key = egui::Button::new(
                    RichText::new("→")
                        .size(11.5)
                        .family(FontFamily::Monospace)
                        .color(TEXT_PRIMARY),
                )
                .fill(BG_ELEVATED)
                .stroke(Stroke::new(1.0_f32, BORDER_HOVER))
                .rounding(Rounding::same(5.0))
                .min_size(Vec2::new(24.0, 20.0));
                if ui
                    .add(right_key)
                    .on_hover_text("Nudge active handle forward (+1s)")
                    .clicked()
                {
                    nudge_click = Some(click_step);
                }

                let left_key = egui::Button::new(
                    RichText::new("←")
                        .size(11.5)
                        .family(FontFamily::Monospace)
                        .color(TEXT_PRIMARY),
                )
                .fill(BG_ELEVATED)
                .stroke(Stroke::new(1.0_f32, BORDER_HOVER))
                .rounding(Rounding::same(5.0))
                .min_size(Vec2::new(24.0, 20.0));
                if ui
                    .add(left_key)
                    .on_hover_text("Nudge active handle backward (-1s)")
                    .clicked()
                {
                    nudge_click = Some(-click_step);
                }

                ui.label(RichText::new("Use").size(11.5).color(TEXT_MUTED));
            });
        });

        if do_reset {
            self.start_time.clear();
            self.end_time.clear();
            self.trim_dragging = None;
            self.trim_preview_until = None;
        }
        if let Some(delta) = nudge_click {
            self.nudge_trim_handle(delta, dur, ui.ctx());
        }

        // Determine whether floating 16:9 frame preview popover should be visible
        let nudge_active = self
            .trim_preview_until
            .map(|until| Instant::now() < until)
            .unwrap_or(false);

        let popover_info: Option<(f64, f32, &str)> = if let Some(handle) = self.trim_dragging {
            let (ts, anchor_x, tag) = if handle == TrimHandle::Start {
                (start_s, secs_to_x(start_s), "START")
            } else {
                (end_s, secs_to_x(end_s), "END")
            };
            Some((ts, anchor_x, tag))
        } else if let Some((hover_s, hx)) = hover_preview {
            Some((hover_s, hx, "SEEK"))
        } else if nudge_active {
            let (ts, anchor_x, tag) = if self.trim_active_handle == TrimHandle::Start {
                (start_s, secs_to_x(start_s), "START")
            } else {
                (end_s, secs_to_x(end_s), "END")
            };
            Some((ts, anchor_x, tag))
        } else {
            None
        };

        if let Some((preview_secs, anchor_x, tag_label)) = popover_info {
            let pop_w = 204.0_f32;
            let pop_h = 115.0_f32;
            let pad = 4.0_f32;
            let box_w = pop_w + pad * 2.0;
            let box_h = pop_h + pad * 2.0;
            let screen = ui.ctx().screen_rect();
            let pop_x = (anchor_x - box_w * 0.5).clamp(
                screen.left() + 8.0,
                (screen.right() - box_w - 8.0).max(screen.left() + 8.0),
            );
            let pop_y = (bar_rect.top() - box_h - 10.0).max(screen.top() + 8.0);

            let display_tex_id = self
                .lookup_cached_frame(preview_secs, dur)
                .map(|t| t.id())
                .or_else(|| self.trim_last_displayed_frame.as_ref().map(|t| t.id()))
                .or(fallback_thumb);
            let is_loading = self.trim_frame_loading || self.trim_frame_pending.is_some();

            egui::Area::new(egui::Id::new("trim_frame_preview_popover"))
                .order(egui::Order::Foreground)
                .interactable(false)
                .fixed_pos(Pos2::new(pop_x, pop_y))
                .show(ui.ctx(), |ui| {
                    let frame_resp = egui::Frame::none()
                        .fill(Color32::from_rgb(10, 11, 13))
                        .rounding(Rounding::same(6.0))
                        .stroke(Stroke::new(1.0_f32, BORDER_HOVER))
                        .inner_margin(egui::Margin::same(pad))
                        .show(ui, |ui| {
                            let img_rect = if let Some(tid) = display_tex_id {
                                let r = ui.add(
                                    egui::Image::from_texture((tid, Vec2::new(pop_w, pop_h)))
                                        .rounding(Rounding::same(3.0)),
                                );
                                ui.painter().rect_stroke(
                                    r.rect,
                                    Rounding::same(3.0),
                                    Stroke::new(1.25_f32, Color32::from_rgb(228, 232, 238)),
                                );
                                r.rect
                            } else {
                                let (r, _) =
                                    ui.allocate_exact_size(Vec2::new(pop_w, pop_h), Sense::hover());
                                ui.painter()
                                    .rect_filled(r, Rounding::same(3.0), BG_ELEVATED);
                                ui.painter().rect_stroke(
                                    r,
                                    Rounding::same(3.0),
                                    Stroke::new(1.25_f32, Color32::from_rgb(228, 232, 238)),
                                );
                                r
                            };

                            // Bottom-right timestamp stamp
                            let ts_galley = ui.painter().layout_no_wrap(
                                format_secs_hms(preview_secs),
                                FontId::monospace(10.5),
                                TEXT_PRIMARY,
                            );
                            let ts_size = ts_galley.size() + Vec2::new(10.0, 4.0);
                            let ts_rect = Rect::from_min_size(
                                Pos2::new(
                                    img_rect.right() - ts_size.x - 5.0,
                                    img_rect.bottom() - ts_size.y - 5.0,
                                ),
                                ts_size,
                            );
                            ui.painter().rect_filled(
                                ts_rect,
                                Rounding::same(4.0),
                                Color32::from_rgba_unmultiplied(0, 0, 0, 215),
                            );
                            ui.painter().galley(
                                ts_rect.min + Vec2::new(5.0, 2.0),
                                ts_galley,
                                TEXT_PRIMARY,
                            );

                            // Bottom-left handle tag or loading status
                            let badge_txt = if is_loading {
                                "Loading frame..."
                            } else {
                                tag_label
                            };
                            let badge_col = if is_loading { ACCENT_GREEN } else { TEXT_MUTED };
                            let lbl_galley = ui.painter().layout_no_wrap(
                                badge_txt.to_string(),
                                FontId::monospace(9.5),
                                badge_col,
                            );
                            let lbl_size = lbl_galley.size() + Vec2::new(8.0, 4.0);
                            let lbl_rect = Rect::from_min_size(
                                Pos2::new(
                                    img_rect.left() + 5.0,
                                    img_rect.bottom() - lbl_size.y - 5.0,
                                ),
                                lbl_size,
                            );
                            ui.painter().rect_filled(
                                lbl_rect,
                                Rounding::same(4.0),
                                Color32::from_rgba_unmultiplied(0, 0, 0, 215),
                            );
                            ui.painter().galley(
                                lbl_rect.min + Vec2::new(4.0, 2.0),
                                lbl_galley,
                                badge_col,
                            );
                        })
                        .response
                        .rect;

                    // Small downward pointer caret aligned to anchor_x
                    let tip_x = anchor_x.clamp(frame_resp.left() + 12.0, frame_resp.right() - 12.0);
                    let base_y = frame_resp.bottom() - 0.5;
                    ui.painter().add(Shape::convex_polygon(
                        vec![
                            Pos2::new(tip_x - 6.0, base_y),
                            Pos2::new(tip_x + 6.0, base_y),
                            Pos2::new(tip_x, base_y + 6.0),
                        ],
                        Color32::from_rgb(10, 11, 13),
                        Stroke::new(1.0_f32, BORDER_HOVER),
                    ));
                });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_preview_url_ignores_whitespace_host_case_slash_and_fragment() {
        assert_eq!(
            normalize_preview_url(" https://Kick.com/somevod/#chat "),
            "https://kick.com/somevod"
        );
    }

    #[test]
    fn normalize_preview_url_keeps_query_that_identifies_clip() {
        let a = normalize_preview_url("https://kick.com/x?clip=clip_aaa");
        let b = normalize_preview_url("https://kick.com/x?clip=clip_bbb");
        assert_ne!(a, b);
    }

    #[test]
    fn cache_insert_replaces_same_key_and_evicts_oldest() {
        let mut entries: Vec<(String, Instant, usize)> = Vec::new();
        for i in 0..PREVIEW_CACHE_CAP {
            put_capped(&mut entries, format!("url-{i}"), i);
        }
        assert_eq!(entries.len(), PREVIEW_CACHE_CAP);
        assert_eq!(
            entries.first().map(|(_, _, v)| *v),
            Some(PREVIEW_CACHE_CAP - 1)
        );

        put_capped(&mut entries, "url-0".to_string(), 99);
        assert_eq!(entries.len(), PREVIEW_CACHE_CAP);
        assert_eq!(entries.first().map(|(_, _, v)| *v), Some(99));
        assert_eq!(entries.iter().filter(|(k, _, _)| k == "url-0").count(), 1);

        put_capped(&mut entries, "url-new".to_string(), 100);
        assert_eq!(entries.len(), PREVIEW_CACHE_CAP);
        assert!(entries.iter().any(|(k, _, _)| k == "url-new"));
        assert!(!entries.iter().any(|(k, _, _)| k == "url-1"));
    }
}
