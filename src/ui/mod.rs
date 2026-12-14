mod preview;
mod tabs;
pub mod widgets;

use eframe::egui::{self, Rounding, Stroke, Vec2};
use std::collections::VecDeque;
#[cfg(unix)]
use std::os::unix::process::CommandExt as UnixCommandExt;
#[cfg(target_os = "windows")]
use std::os::windows::process::CommandExt;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use crate::config::{load_app_config, save_app_config, AppConfig, ContainerExt, Resolution};
use crate::channels::{self, ChannelsState};
use crate::deps::{self, BootstrapPhase, Tool};
use crate::extract::{
    build_output_filepath, extract_kick_vod, looks_like_supported_preview_url,
};
use crate::model::{
    CachedSeekFrame, DownloadItem, DownloadStatus, Tab, TrimHandle, UiNotifier, UpdateReleaseInfo,
    UpdateState, VodPreviewData, VodPreviewState, WorkerEvent, ACCENT_GREEN, ACCENT_HOVER_BG,
    ACCENT_TINT, APP_VERSION, BG_CANVAS, BG_ELEVATED, BG_SURFACE, BORDER_HOVER, BORDER_SUBTLE,
    CHROME_UA, GITHUB_REPO, MAX_COMPLETED_DOWNLOADS, MAX_QUEUE_ITEMS, MAX_TERMINAL_LOGS,
    TEXT_MUTED, TEXT_PRIMARY,
};
use crate::probe::{
    build_ffmpeg_input_args, compute_ffmpeg_progress, estimate_download_size_bytes,
    parse_ffmpeg_header_duration, parse_ffmpeg_header_fps, probe_stream_for_progress,
    read_cr_lf_lines,
};
use crate::queue;
use crate::session::{self, SessionJob, SessionState};
#[cfg(target_os = "windows")]
use crate::process::CREATE_NO_WINDOW;
use crate::process::{
    kill_process_tree_by_pid, set_process_tree_paused, spawn_worker, spawn_worker_handle,
};
use crate::updater::{
    check_github_latest_release, cleanup_leftover_update_files,
    cleanup_leftover_update_files_async, download_and_install_update,
};

fn now_epoch_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

/// Sums yt-dlp sidecar bytes (`<name>.part*`, `<stem>.f<id>.<ext>.part*`, `.ytdl`)
/// for an output path.
fn partial_output_bytes(final_output: &std::path::Path) -> Option<u64> {
    let parent = final_output.parent()?;
    let entries = std::fs::read_dir(parent).ok()?;
    let mut total = 0u64;
    for entry in entries.flatten() {
        let file_name = entry.file_name();
        let Some(file_name) = file_name.to_str() else {
            continue;
        };
        if session::is_partial_sidecar(final_output, file_name) {
            if let Ok(meta) = entry.metadata() {
                total = total.saturating_add(meta.len());
            }
        }
    }
    (total > 0).then_some(total)
}

fn has_partial_output(final_output: &std::path::Path) -> bool {
    partial_output_bytes(final_output).is_some()
}

/// Cached formatted count strings so steady frames avoid repeated `format!` allocations.
pub(crate) struct CachedCountLabels {
    active_len: usize,
    pub active_header: String,
    pub active_badge: String,
    completed_len: usize,
    pub completed_header: String,
    pub completed_badge: String,
    logs_len: usize,
    pub logs_header: String,
    pub logs_badge: String,
    channels_len: usize,
    pub channels_badge: String,
}

impl CachedCountLabels {
    fn new(active: usize, completed: usize, logs: usize, channels: usize) -> Self {
        Self {
            active_len: active,
            active_header: format!("· {}", active),
            active_badge: active.to_string(),
            completed_len: completed,
            completed_header: format!("· {}", completed),
            completed_badge: completed.to_string(),
            logs_len: logs,
            logs_header: format!("· {} lines", logs),
            logs_badge: logs.to_string(),
            channels_len: channels,
            channels_badge: channels.to_string(),
        }
    }

    fn sync(&mut self, active: usize, completed: usize, logs: usize, channels: usize) {
        if active != self.active_len {
            self.active_len = active;
            self.active_header = format!("· {}", active);
            self.active_badge = active.to_string();
        }
        if completed != self.completed_len {
            self.completed_len = completed;
            self.completed_header = format!("· {}", completed);
            self.completed_badge = completed.to_string();
        }
        if logs != self.logs_len {
            self.logs_len = logs;
            self.logs_header = format!("· {} lines", logs);
            self.logs_badge = logs.to_string();
        }
        if channels != self.channels_len {
            self.channels_len = channels;
            self.channels_badge = channels.to_string();
        }
    }
}

pub struct FiveKdApp {
    pub(crate) current_tab: Tab,
    pub(crate) zoom_percent: u32,         // 100 to 150
    pub(crate) applied_zoom_percent: u32, // Avoids redundant set_zoom_factor calls every frame
    pub(crate) zoom_label: String,        // Cached "100%" text, rebuilt only when zoom changes
    pub(crate) count_labels: CachedCountLabels,
    pub(crate) url_input: String,
    pub(crate) start_time: String,
    pub(crate) end_time: String,
    pub(crate) resolution: Resolution,
    pub(crate) container_ext: ContainerExt,
    pub(crate) output_path: String,
    pub(crate) paste_notice: Option<(String, Instant)>,

    pub(crate) preview_state: VodPreviewState,
    pub(crate) preview_cache: preview::PreviewCache,
    pub(crate) preview_request_id: u64,
    pub(crate) preview_waiting_for_tools: bool,
    pub(crate) last_observed_url: String,
    pub(crate) pending_preview_url: Option<(String, Instant)>,

    pub(crate) trim_active_handle: TrimHandle,
    pub(crate) trim_dragging: Option<TrimHandle>,
    pub(crate) trim_preview_target_secs: Option<f64>,
    pub(crate) trim_preview_until: Option<Instant>,
    pub(crate) trim_frame_req_id: u64,
    pub(crate) trim_frame_pending: Option<(f64, Instant)>,
    pub(crate) trim_frame_loading: bool,
    pub(crate) trim_frame_cancel: Arc<AtomicBool>,
    pub(crate) trim_frame_pid: Arc<Mutex<Option<u32>>>,
    pub(crate) trim_frame_cache: VecDeque<CachedSeekFrame>,
    pub(crate) trim_last_displayed_frame: Option<egui::TextureHandle>,

    pub(crate) check_updates_on_launch: bool,
    pub(crate) github_repo: String,
    pub(crate) update_state: UpdateState,
    pub(crate) update_banner_dismissed: bool,
    pub(crate) should_exit_for_update: bool,
    pub(crate) dependency_phase: BootstrapPhase,
    pub(crate) auto_resume: bool,
    pub(crate) session_dirty: bool,
    pub(crate) last_session_save: Instant,
    pub(crate) channels_state: ChannelsState,
    pub(crate) channel_input: String,
    pub(crate) auto_archive_enabled: bool,
    pub(crate) channel_poll_seconds: u64,
    pub(crate) channel_poll_inflight: bool,
    pub(crate) last_channel_poll: Option<Instant>,

    pub(crate) active_downloads: Vec<DownloadItem>,
    pub(crate) completed_downloads: Vec<DownloadItem>,
    pub(crate) terminal_logs: VecDeque<String>,
    pub(crate) next_id: usize,

    pub(crate) tx: Sender<WorkerEvent>,
    pub(crate) rx: Receiver<WorkerEvent>,
    pub(crate) notifier: UiNotifier,
}

impl FiveKdApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let mut visuals = egui::Visuals::dark();
        visuals.panel_fill = BG_CANVAS;
        visuals.window_fill = BG_SURFACE;
        visuals.window_stroke = Stroke::new(1.0_f32, BORDER_HOVER);
        visuals.window_rounding = Rounding::same(8.0);
        visuals.extreme_bg_color = BG_ELEVATED;
        visuals.faint_bg_color = BG_SURFACE;
        visuals.selection.bg_fill = ACCENT_TINT;
        visuals.selection.stroke = Stroke::new(1.25_f32, ACCENT_GREEN);
        visuals.hyperlink_color = ACCENT_GREEN;
        visuals.override_text_color = Some(TEXT_PRIMARY);

        // Calm, modern interactive widget states
        visuals.widgets.noninteractive.bg_fill = BG_SURFACE;
        visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, BORDER_SUBTLE);
        visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, TEXT_MUTED);
        visuals.widgets.noninteractive.rounding = Rounding::same(6.0);

        visuals.widgets.inactive.bg_fill = BG_ELEVATED;
        visuals.widgets.inactive.weak_bg_fill = BG_ELEVATED;
        visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, BORDER_SUBTLE);
        visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
        visuals.widgets.inactive.rounding = Rounding::same(6.0);

        visuals.widgets.hovered.bg_fill = BG_ELEVATED;
        visuals.widgets.hovered.weak_bg_fill = BG_ELEVATED;
        visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, ACCENT_GREEN);
        visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
        visuals.widgets.hovered.rounding = Rounding::same(6.0);

        visuals.widgets.active.bg_fill = ACCENT_HOVER_BG;
        visuals.widgets.active.weak_bg_fill = ACCENT_HOVER_BG;
        visuals.widgets.active.bg_stroke = Stroke::new(1.25_f32, ACCENT_GREEN);
        visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, ACCENT_GREEN);
        visuals.widgets.active.rounding = Rounding::same(6.0);

        visuals.widgets.open.bg_fill = BG_ELEVATED;
        visuals.widgets.open.weak_bg_fill = BG_ELEVATED;
        visuals.widgets.open.bg_stroke = Stroke::new(1.25_f32, ACCENT_GREEN);
        visuals.widgets.open.fg_stroke = Stroke::new(1.0_f32, ACCENT_GREEN);
        visuals.widgets.open.rounding = Rounding::same(6.0);

        cc.egui_ctx.set_visuals(visuals);
        cc.egui_ctx.style_mut(|style| {
            style.spacing.item_spacing = Vec2::new(8.0, 8.0);
            style.spacing.button_padding = Vec2::new(12.0, 6.0);
            style.spacing.scroll.bar_width = 6.0;
        });

        // Remove any leftover installer or temporary update files from a prior update
        cleanup_leftover_update_files_async();

        let cfg = load_app_config();
        let (tx, rx) = channel();
        let notifier = UiNotifier::new(cc.egui_ctx.clone());

        let mut logs = VecDeque::with_capacity(64);
        logs.push_back(format!(
            "[info] 5KD - 5wi's Kick Downloader ({}) initialized.",
            APP_VERSION
        ));
        logs.push_back("[info] Integrated Kick VOD Extractor ready.".to_string());
        if !cfg.output_path.is_empty() {
            logs.push_back(format!(
                "[config] Restored output destination: {}",
                cfg.output_path
            ));
        }

        let effective_repo = if !cfg.github_repo.trim().is_empty() {
            cfg.github_repo.trim().to_string()
        } else {
            GITHUB_REPO.to_string()
        };

        let initial_logs_len = logs.len();
        let auto_resume = cfg.auto_resume;
        let channels_state = channels::load_channels();
        let mut app = Self {
            current_tab: Tab::Downloads,
            zoom_percent: cfg.zoom_percent,
            applied_zoom_percent: 0, // Applies saved zoom_percent on the very first frame
            zoom_label: format!("{}%", cfg.zoom_percent),
            count_labels: CachedCountLabels::new(0, 0, initial_logs_len, channels_state.channels.len()),
            url_input: String::new(),
            start_time: String::new(),
            end_time: String::new(),
            resolution: Resolution::from_short_label(&cfg.resolution),
            container_ext: ContainerExt::from_str(&cfg.container_ext),
            output_path: cfg.output_path,
            paste_notice: None,
            preview_state: VodPreviewState::Idle,
            preview_cache: preview::PreviewCache::default(),
            preview_request_id: 0,
            preview_waiting_for_tools: false,
            last_observed_url: String::new(),
            pending_preview_url: None,
            trim_active_handle: TrimHandle::Start,
            trim_dragging: None,
            trim_preview_target_secs: None,
            trim_preview_until: None,
            trim_frame_req_id: 0,
            trim_frame_pending: None,
            trim_frame_loading: false,
            trim_frame_cancel: Arc::new(AtomicBool::new(false)),
            trim_frame_pid: Arc::new(Mutex::new(None)),
            trim_frame_cache: VecDeque::with_capacity(64),
            trim_last_displayed_frame: None,
            check_updates_on_launch: cfg.check_updates_on_launch,
            github_repo: effective_repo,
            update_state: UpdateState::Idle,
            update_banner_dismissed: false,
            should_exit_for_update: false,
            dependency_phase: BootstrapPhase::Unknown,
            auto_resume,
            session_dirty: false,
            last_session_save: Instant::now(),
            channels_state,
            channel_input: String::new(),
            auto_archive_enabled: cfg.auto_archive_enabled,
            channel_poll_seconds: cfg.channel_poll_seconds,
            channel_poll_inflight: false,
            last_channel_poll: None,
            active_downloads: Vec::new(),
            completed_downloads: Vec::new(),
            terminal_logs: logs,
            next_id: 1,
            tx,
            rx,
            notifier,
        };

        if app.check_updates_on_launch && !app.github_repo.trim().is_empty() {
            app.check_for_updates();
        }
        let restored = session::load_session().restored(app.auto_resume);
        app.restore_session(restored);
        app.start_dependency_bootstrap();

        app
    }

    fn restore_session(&mut self, state: SessionState) {
        let mut max_id = 0usize;
        let queue_len = state.queue.len();
        let recent_len = state.recent.len();
        for job in state.queue {
            max_id = max_id.max(job.id);
            self.active_downloads.push(Self::job_to_item(job));
        }
        for job in state.recent {
            max_id = max_id.max(job.id);
            self.completed_downloads.push(Self::job_to_item(job));
        }
        self.completed_downloads.truncate(MAX_COMPLETED_DOWNLOADS);
        self.active_downloads.truncate(MAX_QUEUE_ITEMS);
        self.next_id = max_id + 1;
        if queue_len > 0 || recent_len > 0 {
            self.push_log(format!(
                "[session] Restored {} queued/interrupted job(s) and {} recent job(s).",
                queue_len, recent_len
            ));
        }
        self.session_dirty = false;
    }

    fn job_to_item(job: SessionJob) -> DownloadItem {
        let mut status_text = job.status_text;
        if job.status == DownloadStatus::Interrupted {
            if let Some(path) = &job.resolved_output {
                if has_partial_output(std::path::Path::new(path)) {
                    status_text = "Interrupted · partial file found, resuming...".to_string();
                }
            }
        }
        DownloadItem {
            id: job.id,
            title: job.title,
            url: if job.url.is_empty() {
                job.source_url.clone()
            } else {
                job.url
            },
            source_url: job.source_url,
            output_path: job.output_path,
            resolved_output: job.resolved_output,
            saved_file_path: job.saved_file_path,
            specs: job.specs,
            progress: job.progress,
            status_text,
            last_status_text: String::new(),
            status: job.status,
            paused: false,
            start_requested: job.start_requested,
            start_time: job.start_time,
            end_time: job.end_time,
            resolution: Resolution::from_short_label(&job.resolution),
            container_ext: ContainerExt::from_str(&job.container_ext),
            prefetched_meta: None,
            pause_flag: Arc::new(AtomicBool::new(false)),
            cancel_flag: Arc::new(AtomicBool::new(false)),
            child_pid: Arc::new(Mutex::new(None)),
        }
    }

    fn job_from_item(item: &DownloadItem) -> SessionJob {
        SessionJob {
            id: item.id,
            source_url: item.source_url.clone(),
            title: item.title.clone(),
            url: item.url.clone(),
            output_path: item.output_path.clone(),
            resolved_output: item.resolved_output.clone(),
            saved_file_path: item.saved_file_path.clone(),
            specs: item.specs.clone(),
            progress: item.progress,
            status_text: item.status_text.clone(),
            status: item.status,
            start_requested: item.start_requested,
            start_time: item.start_time.clone(),
            end_time: item.end_time.clone(),
            resolution: item.resolution.short_label().to_string(),
            container_ext: item.container_ext.as_str().to_string(),
        }
    }

    fn persist_session(&mut self) {
        let state = SessionState {
            queue: self
                .active_downloads
                .iter()
                .map(Self::job_from_item)
                .collect(),
            recent: self
                .completed_downloads
                .iter()
                .map(Self::job_from_item)
                .collect(),
        };
        match session::save_session(&state) {
            Ok(()) => self.session_dirty = false,
            Err(error) => self.push_log(format!("[session error] {}", error)),
        }
        self.last_session_save = Instant::now();
    }

    fn mark_session_dirty(&mut self) {
        self.session_dirty = true;
    }

    fn save_channels_state(&mut self) {
        if let Err(error) = channels::save_channels(&self.channels_state) {
            self.push_log(format!("[channels error] {}", error));
        }
    }

    fn follow_channel(&mut self, raw: &str) {
        let Some(slug) = channels::normalize_slug(raw) else {
            self.push_log("[channels] Enter a valid Kick channel name or URL.".to_string());
            return;
        };
        if self
            .channels_state
            .channels
            .iter()
            .any(|channel| channel.slug == slug)
        {
            self.push_log(format!("[channels] Already following '{}'.", slug));
            return;
        }
        self.channels_state
            .channels
            .push(channels::FollowedChannel::new(slug.clone()));
        self.save_channels_state();
        self.push_log(format!("[channels] Following '{}' (first poll seeds).", slug));
    }

    fn start_channel_poll(&mut self) {
        if self.channel_poll_inflight {
            return;
        }
        let followed = self.channels_state.channels.clone();
        if !followed.iter().any(|channel| channel.enabled) {
            return;
        }
        self.channel_poll_inflight = true;
        self.last_channel_poll = Some(Instant::now());
        let tx_worker = self.tx.clone();
        let notifier_worker = self.notifier.clone();
        let tx_send = self.tx.clone();
        let notifier_send = self.notifier.clone();
        spawn_worker("channels", tx_send, notifier_send, move || {
            for result in channels::poll_enabled(&followed) {
                let _ = tx_worker.send(WorkerEvent::ChannelPolled(result));
                notifier_worker.wake_throttled();
            }
            let _ = tx_worker.send(WorkerEvent::ChannelPollDone);
            notifier_worker.wake_immediate();
        });
    }

    fn handle_channel_result(&mut self, result: channels::ChannelPollResult) {
        if let Some(error) = result.error {
            self.push_log(format!(
                "[channels] '{}' check failed (will retry): {}",
                result.slug, error
            ));
            return;
        }
        let Some(index) = self
            .channels_state
            .channels
            .iter()
            .position(|channel| channel.slug == result.slug)
        else {
            return;
        };
        let seed = self.channels_state.channels[index].last_checked.is_none();
        if !seed && !self.has_chosen_folder() {
            // No destination folder yet: hold the items instead of queueing downloads that
            // would fail. `last_checked` stays unset, so the channel still seeds on the first
            // poll after a folder is chosen.
            self.push_log(format!(
                "[channels] No output folder chosen; skipping auto-archive for '{}' ({} new item(s)); will seed after a folder is set.",
                result.slug,
                result.items.len()
            ));
            return;
        }
        let fresh = if seed || self.auto_archive_enabled {
            channels::take_new(
                &mut self.channels_state.channels[index],
                &result.items,
                seed,
            )
        } else {
            Vec::new()
        };
        self.channels_state.channels[index].last_checked = Some(now_epoch_secs());
        if seed {
            self.push_log(format!(
                "[channels] Seeded '{}' with {} existing item(s); future items will auto-queue.",
                result.slug,
                result.items.len()
            ));
        } else if !self.auto_archive_enabled && !result.items.is_empty() {
            self.push_log(format!(
                "[channels] Auto-archive paused; '{}' items stay queued for when you re-enable it.",
                result.slug
            ));
        }
        for item in fresh {
            self.push_log(format!("[auto-archive] {} -> {}", result.slug, item.title));
            self.enqueue_url_with_times(item.url, true, String::new(), String::new());
        }
        self.save_channels_state();
        self.mark_session_dirty();
    }

    pub(crate) fn start_dependency_bootstrap(&mut self) {
        if matches!(
            self.dependency_phase,
            BootstrapPhase::Checking | BootstrapPhase::Installing { .. }
        ) {
            return;
        }
        self.dependency_phase = BootstrapPhase::Checking;
        let tx = self.tx.clone();
        let notifier = self.notifier.clone();
        let tx_worker = tx.clone();
        let notifier_worker = notifier.clone();
        spawn_worker("deps", tx, notifier, move || {
            let tx_emit = tx_worker.clone();
            let notifier_emit = notifier_worker.clone();
            let result = deps::bootstrap_tools(move |event| match event {
                deps::BootstrapEvent::Phase(phase) => {
                    let _ = tx_emit.send(WorkerEvent::DependencyPhase(phase));
                    notifier_emit.wake_throttled();
                }
                deps::BootstrapEvent::Log(line) => {
                    let _ = tx_emit.send(WorkerEvent::Log(line));
                    notifier_emit.wake_throttled();
                }
            });
            if let Err(error) = result {
                let _ = tx_worker.send(WorkerEvent::Log(format!("[deps error] {}", error)));
                let _ = tx_worker.send(WorkerEvent::DependencyPhase(BootstrapPhase::Failed {
                    message: error,
                }));
                notifier_worker.wake_immediate();
            }
        });
    }

    pub(crate) fn persist_config(&mut self) {
        let cfg = AppConfig {
            output_path: self.output_path.clone(),
            zoom_percent: self.zoom_percent,
            resolution: self.resolution.short_label().to_string(),
            container_ext: self.container_ext.as_str().to_string(),
            check_updates_on_launch: self.check_updates_on_launch,
            github_repo: if self.github_repo.trim() == GITHUB_REPO {
                String::new()
            } else {
                self.github_repo.trim().to_string()
            },
            auto_resume: self.auto_resume,
            auto_archive_enabled: self.auto_archive_enabled,
            channel_poll_seconds: self.channel_poll_seconds,
        };
        if let Err(err) = save_app_config(&cfg) {
            self.push_log(format!("[config error] Failed to save config: {}", err));
        }
    }

    pub(crate) fn check_for_updates(&mut self) {
        if matches!(
            self.update_state,
            UpdateState::Checking | UpdateState::Downloading { .. } | UpdateState::Installing(_)
        ) {
            return;
        }
        let repo = self.github_repo.trim().to_string();
        if repo.is_empty() {
            self.update_state = UpdateState::Error(
                "GitHub repository not configured yet. Enter owner/repo below.".to_string(),
            );
            return;
        }
        self.update_state = UpdateState::Checking;
        self.update_banner_dismissed = false;
        self.push_log(format!(
            "[updater] Checking GitHub ({}) for newer releases...",
            repo
        ));

        let tx = self.tx.clone();
        let notifier = self.notifier.clone();
        let tx_worker = tx.clone();
        let notifier_worker = notifier.clone();
        spawn_worker("update-check", tx, notifier, move || {
            let res = check_github_latest_release(&repo);
            match &res {
                Ok(Some(info)) => {
                    let _ = tx_worker.send(WorkerEvent::Log(format!(
                        "[updater] Update available: {} ({})",
                        info.tag_name, info.asset_name
                    )));
                }
                Ok(None) => {
                    let _ = tx_worker.send(WorkerEvent::Log(format!(
                        "[updater] 5KD is up to date ({}).",
                        APP_VERSION
                    )));
                }
                Err(e) => {
                    let _ = tx_worker.send(WorkerEvent::Log(format!("[updater error] {}", e)));
                }
            }
            let _ = tx_worker.send(WorkerEvent::UpdateChecked(res));
            notifier_worker.wake_immediate();
        });
    }

    pub(crate) fn start_in_app_update(&mut self, info: UpdateReleaseInfo) {
        if matches!(
            self.update_state,
            UpdateState::Downloading { .. } | UpdateState::Installing(_)
        ) {
            return;
        }
        self.persist_config();
        self.update_state = UpdateState::Downloading {
            tag_name: info.tag_name.clone(),
            asset_name: info.asset_name.clone(),
            downloaded: 0,
            total: info.asset_size,
        };
        self.push_log(format!(
            "[updater] Downloading {} ({}) directly inside 5KD...",
            info.asset_name, info.tag_name
        ));

        let tx = self.tx.clone();
        let notifier = self.notifier.clone();
        let tx_worker = tx.clone();
        let notifier_worker = notifier.clone();
        spawn_worker("update-install", tx, notifier, move || {
            match download_and_install_update(&info, &tx_worker, &notifier_worker) {
                Ok(()) => {
                    let _ = tx_worker.send(WorkerEvent::UpdateReadyToRestart(info.tag_name));
                    notifier_worker.wake_immediate();
                }
                Err(e) => {
                    cleanup_leftover_update_files();
                    let _ = tx_worker.send(WorkerEvent::Log(format!("[updater error] {}", e)));
                    let _ = tx_worker.send(WorkerEvent::UpdateFailed(e));
                    notifier_worker.wake_immediate();
                }
            }
        });
    }

    pub(crate) fn push_log(&mut self, line: String) {
        if self.terminal_logs.len() >= MAX_TERMINAL_LOGS {
            self.terminal_logs.pop_front();
        }
        self.terminal_logs.push_back(line);
    }

    /// Insert a finished download at the front (newest first), keeping the list bounded.
    pub(crate) fn push_completed(&mut self, item: DownloadItem) {
        self.completed_downloads.insert(0, item);
        if self.completed_downloads.len() > MAX_COMPLETED_DOWNLOADS {
            self.completed_downloads.truncate(MAX_COMPLETED_DOWNLOADS);
        }
    }

    pub(crate) fn has_chosen_folder(&self) -> bool {
        !self.output_path.trim().is_empty()
    }

    /// Re-queues a failed history entry. The worker re-extracts a fresh manifest,
    /// mirroring the Android retry path (signed Kick URLs expire).
    pub(crate) fn retry_failed_download(&mut self, id: usize) {
        let Some(item) = self
            .completed_downloads
            .iter()
            .find(|item| item.id == id && item.status == DownloadStatus::Failed)
            .cloned()
        else {
            return;
        };
        if !self.ensure_deps_ready() {
            return;
        }
        // `url` may have been overwritten with the expired signed `m3u8_url`
        // (WorkerEvent::Extracted); prefer the stable source URL when known.
        let retry_url = if item.source_url.is_empty() {
            item.url.clone()
        } else {
            item.source_url.clone()
        };
        if self.enqueue_item(
            retry_url,
            true,
            item.start_time.clone(),
            item.end_time.clone(),
            item.resolution,
            item.container_ext,
            item.output_path.clone(),
        ) {
            self.pump_queue();
        }
    }

    fn ensure_deps_ready(&mut self) -> bool {
        if let Err(error) = deps::resolve_all() {
            self.push_log(format!("[deps] Cannot start download yet: {}", error));
            self.start_dependency_bootstrap();
            return false;
        }
        true
    }

    pub(crate) fn toggle_pause_download(&mut self, id: usize) {
        let mut log_msg: Option<String> = None;
        if let Some(item) = self.active_downloads.iter_mut().find(|i| i.id == id) {
            let next_paused = !item.paused;
            item.paused = next_paused;
            item.pause_flag.store(next_paused, Ordering::SeqCst);

            if let Ok(guard) = item.child_pid.lock() {
                if let Some(pid) = *guard {
                    let _ = set_process_tree_paused(pid, next_paused);
                }
            }

            if next_paused {
                if item.status_text != "Paused by user" {
                    item.last_status_text = item.status_text.clone();
                }
                item.status_text = "Paused by user".to_string();
                log_msg = Some(format!(
                    "[pause] Download #{} paused by user: {}",
                    id, item.title
                ));
            } else {
                item.status_text = if item.last_status_text.is_empty() {
                    "Resuming stream via yt-dlp + ffmpeg...".to_string()
                } else {
                    item.last_status_text.clone()
                };
                log_msg = Some(format!(
                    "[resume] Download #{} resumed by user: {}",
                    id, item.title
                ));
            }
        }
        if let Some(msg) = log_msg {
            self.push_log(msg);
        }
    }

    pub(crate) fn cancel_download(&mut self, id: usize) {
        self.cancel_download_inner(id);
        self.pump_queue();
    }

    fn cancel_download_inner(&mut self, id: usize) {
        if let Some(pos) = self.active_downloads.iter().position(|i| i.id == id) {
            let mut item = self.active_downloads.remove(pos);
            item.cancel_flag.store(true, Ordering::SeqCst);
            item.pause_flag.store(false, Ordering::SeqCst);
            item.paused = false;

            if let Ok(guard) = item.child_pid.lock() {
                if let Some(pid) = *guard {
                    kill_process_tree_by_pid(pid);
                }
            }

            self.push_log(format!(
                "[cancel] Download #{} canceled by user: {}",
                id, item.title
            ));
            if let Some(path) = &item.resolved_output {
                session::cleanup_partial_output(std::path::Path::new(path));
            }
            item.status = DownloadStatus::Canceled;
            item.status_text = "Canceled by user".to_string();
            self.push_completed(item);
            self.mark_session_dirty();
        }
    }

    fn enqueue_url(&mut self, raw_url: String, start_requested: bool) -> bool {
        let start_time = self.start_time.trim().to_string();
        let end_time = self.end_time.trim().to_string();
        self.enqueue_url_with_times(raw_url, start_requested, start_time, end_time)
    }

    fn enqueue_url_with_times(
        &mut self,
        raw_url: String,
        start_requested: bool,
        start_time: String,
        end_time: String,
    ) -> bool {
        let res = self.resolution;
        let ext = self.container_ext;
        let custom_out = self.output_path.trim().to_string();
        self.enqueue_item(raw_url, start_requested, start_time, end_time, res, ext, custom_out)
    }

    /// Enqueue with explicit job settings, so a retry keeps the failed item's
    /// recorded quality, container, output path, and trim bounds.
    fn enqueue_item(
        &mut self,
        raw_url: String,
        start_requested: bool,
        start_time: String,
        end_time: String,
        res: Resolution,
        ext: ContainerExt,
        custom_out: String,
    ) -> bool {
        if self.active_downloads.len() >= MAX_QUEUE_ITEMS {
            self.push_log(format!(
                "[queue] Queue full ({} items); skipped {}.",
                MAX_QUEUE_ITEMS, raw_url
            ));
            return false;
        }
        let normalized = queue::normalize_url(&raw_url);
        let duplicate = self
            .active_downloads
            .iter()
            .any(|item| queue::normalize_url(&item.source_url) == normalized);
        if duplicate {
            self.push_log(format!("[queue] Duplicate skipped: {}", raw_url));
            return false;
        }
        let prefetched_meta = match &self.preview_state {
            VodPreviewState::Ready(data)
                if queue::normalize_url(&data.source_url) == queue::normalize_url(&raw_url) =>
            {
                Some(data.meta.clone())
            }
            _ => None,
        };

        let id = self.next_id;
        self.next_id += 1;

        let initial_title = prefetched_meta
            .as_ref()
            .map(|m| format!("{} ({})", m.session_title, m.duration_formatted))
            .unwrap_or_else(|| format!("Queued: {}", raw_url));
        let item = DownloadItem {
            id,
            title: initial_title,
            url: raw_url.clone(),
            source_url: raw_url,
            output_path: custom_out,
            resolved_output: None,
            saved_file_path: None,
            specs: format!("{} · {}", res.short_label(), ext.upper()),
            progress: 0.0,
            status_text: "Queued".to_string(),
            last_status_text: "Queued".to_string(),
            status: DownloadStatus::Queued,
            paused: false,
            start_requested,
            start_time,
            end_time,
            resolution: res,
            container_ext: ext,
            prefetched_meta,
            pause_flag: Arc::new(AtomicBool::new(false)),
            cancel_flag: Arc::new(AtomicBool::new(false)),
            child_pid: Arc::new(Mutex::new(None)),
        };
        self.active_downloads.push(item);
        self.mark_session_dirty();
        true
    }

    pub(crate) fn pump_queue(&mut self) {
        let statuses: Vec<DownloadStatus> =
            self.active_downloads.iter().map(|item| item.status).collect();
        let requested: Vec<bool> = self
            .active_downloads
            .iter()
            .map(|item| item.start_requested)
            .collect();
        let Some(pos) = queue::next_start_index(&statuses, &requested) else {
            return;
        };

        {
            let item = &mut self.active_downloads[pos];
            item.status = DownloadStatus::Active;
            item.paused = false;
            item.status_text = if item.prefetched_meta.is_some() {
                "Preparing stream via yt-dlp + ffmpeg...".to_string()
            } else {
                "Extracting Master M3U8 URL from Kick...".to_string()
            };
            item.last_status_text = item.status_text.clone();
        }

        let item = self.active_downloads[pos].clone();
        self.mark_session_dirty();
        self.push_log(format!(
            "[queue] Starting download #{}: {}",
            item.id, item.title
        ));
        self.spawn_item_download(item);
    }

    pub(crate) fn start_all_queued(&mut self) {
        for item in &mut self.active_downloads {
            if matches!(item.status, DownloadStatus::Queued | DownloadStatus::Interrupted) {
                item.start_requested = true;
            }
        }
        self.pump_queue();
    }

    pub(crate) fn start_queued_download(&mut self, id: usize) {
        if let Some(item) = self
            .active_downloads
            .iter_mut()
            .find(|item| {
                item.id == id
                    && matches!(
                        item.status,
                        DownloadStatus::Queued | DownloadStatus::Interrupted
                    )
            })
        {
            item.start_requested = true;
        }
        self.pump_queue();
    }

    pub(crate) fn cancel_all_queued(&mut self) {
        let ids: Vec<usize> = self
            .active_downloads
            .iter()
            .filter(|item| {
                matches!(
                    item.status,
                    DownloadStatus::Queued | DownloadStatus::Interrupted
                )
            })
            .map(|item| item.id)
            .collect();
        for id in ids {
            self.cancel_download_inner(id);
        }
        self.pump_queue();
    }

    pub(crate) fn start_download(&mut self) {
        let input = self.url_input.trim().to_string();
        if input.is_empty() || !self.has_chosen_folder() {
            return;
        }
        if let Err(error) = crate::probe::build_ffmpeg_input_args(&self.start_time, &self.end_time) {
            self.push_log(format!("[slice error] {}", error));
            self.paste_notice = Some((format!("Invalid trim times: {}", error), Instant::now()));
            return;
        }
        if !self.ensure_deps_ready() {
            return;
        }

        let mut existing: Vec<String> = self
            .active_downloads
            .iter()
            .map(|item| queue::normalize_url(&item.source_url))
            .collect();
        let mut added = 0usize;
        for raw_url in queue::split_urls(&input) {
            if !looks_like_supported_preview_url(&raw_url) {
                self.push_log(format!("[queue] Skipped unsupported URL: {}", raw_url));
                continue;
            }
            let key = queue::normalize_url(&raw_url);
            if existing.iter().any(|url| url == &key) {
                self.push_log(format!("[queue] Skipped duplicate URL: {}", raw_url));
                continue;
            }
            existing.push(key);
            if self.enqueue_url(raw_url, true) {
                added += 1;
            }
        }

        if added > 0 {
            self.url_input.clear();
            self.last_observed_url.clear();
            self.dismiss_vod_preview();
            // Trim bounds belong to the batch just queued; keep them out of the next VOD.
            self.start_time.clear();
            self.end_time.clear();
            self.pump_queue();
        } else {
            self.push_log("[queue] No new URLs were added.".to_string());
        }
    }

    fn spawn_item_download(&mut self, item: DownloadItem) {
        let DownloadItem {
            id,
            source_url: raw_url,
            output_path: custom_out,
            start_time: start_t,
            end_time: end_t,
            resolution: res,
            container_ext: ext,
            prefetched_meta,
            resolved_output,
            pause_flag,
            cancel_flag,
            child_pid,
            ..
        } = item;
        let tx = self.tx.clone();
        let notifier = self.notifier.clone();
        let tx_worker = tx.clone();
        let notifier_worker = notifier.clone();
        spawn_worker("download", tx, notifier, move || {
            let extracted = if let Some(meta) = prefetched_meta {
                let _ = tx_worker.send(WorkerEvent::Log(format!(
                    "[extractor] Using prefetched metadata for '{}' ({}): {}",
                    meta.session_title, meta.source_type, meta.m3u8_url
                )));
                let _ = tx_worker.send(WorkerEvent::Extracted(id, meta.clone()));
                notifier_worker.wake_immediate();
                meta
            } else {
                let _ = tx_worker.send(WorkerEvent::Log(format!(
                    "[extractor] Analyzing URL: {}",
                    raw_url
                )));
                notifier_worker.wake_immediate();

                match extract_kick_vod(&raw_url, &tx_worker) {
                    Ok(meta) => {
                        if cancel_flag.load(Ordering::SeqCst) {
                            return;
                        }
                        let _ = tx_worker.send(WorkerEvent::Log(format!(
                            "[extractor] Extracted '{}' ({}): {}",
                            meta.session_title, meta.source_type, meta.m3u8_url
                        )));
                        let _ = tx_worker.send(WorkerEvent::Extracted(id, meta.clone()));
                        notifier_worker.wake_immediate();
                        meta
                    }
                    Err(e) => {
                        if cancel_flag.load(Ordering::SeqCst) {
                            return;
                        }
                        let _ = tx_worker.send(WorkerEvent::Log(format!("[extractor error] {}", e)));
                        let _ = tx_worker.send(WorkerEvent::Finished(id, false, e, None));
                        notifier_worker.wake_immediate();
                        return;
                    }
                }
            };

            if cancel_flag.load(Ordering::SeqCst) {
                return;
            }

            let progress_target = probe_stream_for_progress(
                &extracted.m3u8_url,
                res,
                extracted.duration_secs,
                &start_t,
                &end_t,
                &tx_worker,
            );
            if cancel_flag.load(Ordering::SeqCst) {
                return;
            }
            while pause_flag.load(Ordering::SeqCst) {
                if cancel_flag.load(Ordering::SeqCst) {
                    return;
                }
                thread::sleep(Duration::from_millis(120));
            }

            // Pull the VOD/Clip title and make it the name of the output file.
            // Resuming must keep the exact path so the existing .part file resumes.
            let final_output = resolved_output.unwrap_or_else(|| {
                build_output_filepath(
                    &custom_out,
                    &extracted.session_title,
                    &extracted.channel_slug,
                    ext.as_str(),
                )
            });

            if let Some(expected) = estimate_download_size_bytes(&extracted, res, &start_t, &end_t)
            {
                if let Some(partial) = partial_output_bytes(std::path::Path::new(&final_output)) {
                    if expected > 0 && partial > 0 {
                        let ratio = (partial as f64 / expected as f64).clamp(0.0, 0.99) as f32;
                        let _ = tx_worker.send(WorkerEvent::Progress(
                            id,
                            ratio,
                            "Resuming from partial file...".to_string(),
                        ));
                        notifier_worker.wake_immediate();
                    }
                }
            }

            let mut cmd = deps::tool_command(Tool::YtDlp);
            cmd.args([
                "-f",
                res.ytdlp_format(),
                "-N",
                "8",
                "--user-agent",
                CHROME_UA,
                "--add-header",
                "Origin:https://kick.com",
                "--add-header",
                "Referer:https://kick.com/",
                "--downloader",
                "ffmpeg",
            ]);
            match deps::resolve_all() {
                Ok(tools) => {
                    cmd.arg("--ffmpeg-location").arg(&tools.ffmpeg);
                }
                Err(error) => {
                    let _ = tx_worker.send(WorkerEvent::Log(format!("[deps error] {}", error)));
                    let _ = tx_worker.send(WorkerEvent::Finished(id, false, error, None));
                    notifier_worker.wake_immediate();
                    return;
                }
            }

            match build_ffmpeg_input_args(&start_t, &end_t) {
                Ok(Some(ff_args)) => {
                    cmd.arg("--downloader-args").arg(ff_args);
                }
                Ok(None) => {}
                Err(error) => {
                    let message = format!("[slice error] {}", error);
                    let _ = tx_worker.send(WorkerEvent::Log(message.clone()));
                    let _ = tx_worker.send(WorkerEvent::Finished(id, false, message, None));
                    notifier_worker.wake_immediate();
                    return;
                }
            }

            cmd.arg("-o")
                .arg(&final_output)
                .arg("--")
                .arg(&extracted.m3u8_url)
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped());

            #[cfg(target_os = "windows")]
            cmd.creation_flags(CREATE_NO_WINDOW);
            #[cfg(unix)]
            cmd.process_group(0);

            let _ = tx_worker.send(WorkerEvent::Log(format!(
                ">>> Saving VOD/Clip as -> {}",
                final_output
            )));
            let _ = tx_worker.send(WorkerEvent::ResolvedOutput(id, final_output.clone()));
            notifier_worker.wake_immediate();

            match cmd.spawn() {
                Ok(mut child) => {
                    let spawned_pid = child.id();
                    if let Ok(mut guard) = child_pid.lock() {
                        *guard = Some(spawned_pid);
                    }
                    if cancel_flag.load(Ordering::SeqCst) {
                        let _ = child.kill();
                        kill_process_tree_by_pid(spawned_pid);
                        return;
                    }
                    if pause_flag.load(Ordering::SeqCst) {
                        let _ = set_process_tree_paused(spawned_pid, true);
                    }

                    let stderr_handle = child.stderr.take().map(|stderr| {
                        let tx_err = tx_worker.clone();
                        let cancel_err = cancel_flag.clone();
                        let notifier_err = notifier_worker.clone();
                        let tx_err_guard = tx_err.clone();
                        let notifier_err_guard = notifier_err.clone();
                        let mut target_err = progress_target;
                        spawn_worker_handle("download-stderr", tx_err_guard, notifier_err_guard, move || {
                            let mut last_prog = Instant::now()
                                .checked_sub(Duration::from_secs(1))
                                .unwrap_or_else(Instant::now);
                            let mut last_prog_log = Instant::now()
                                .checked_sub(Duration::from_secs(1))
                                .unwrap_or_else(Instant::now);

                            read_cr_lf_lines(stderr, |line| {
                                if cancel_err.load(Ordering::SeqCst) {
                                    return false;
                                }

                                if target_err.duration_secs.is_none() {
                                    if let Some(dur) = parse_ffmpeg_header_duration(&line) {
                                        target_err.update_from_stream_duration(dur);
                                    }
                                }
                                if target_err.fps.is_none() {
                                    if let Some(fps) = parse_ffmpeg_header_fps(&line) {
                                        target_err.update_fps(fps);
                                    }
                                }

                                let is_progress_line =
                                    line.contains("frame=") || line.contains("time=");
                                if is_progress_line {
                                    if last_prog.elapsed() >= Duration::from_millis(80) {
                                        last_prog = Instant::now();
                                        let (ratio_opt, status_text) =
                                            compute_ffmpeg_progress(&line, &target_err);
                                        let prog_val = ratio_opt.unwrap_or(-1.0);
                                        let _ = tx_err.send(WorkerEvent::Progress(
                                            id,
                                            prog_val,
                                            status_text,
                                        ));
                                    }
                                    if last_prog_log.elapsed() >= Duration::from_millis(500) {
                                        last_prog_log = Instant::now();
                                        let _ = tx_err.send(WorkerEvent::Log(line));
                                    }
                                } else {
                                    let _ = tx_err.send(WorkerEvent::Log(line));
                                }
                                notifier_err.wake_throttled();
                                true
                            });
                        })
                    });

                    if let Some(stdout) = child.stdout.take() {
                        read_cr_lf_lines(stdout, |line| {
                            if cancel_flag.load(Ordering::SeqCst) {
                                return false;
                            }
                            if let Some(pct_idx) = line.find('%') {
                                let before = &line[..pct_idx];
                                if let Some(num_str) = before.split_whitespace().last() {
                                    if let Ok(pct) = num_str.parse::<f32>() {
                                        let _ = tx_worker.send(WorkerEvent::Progress(
                                            id,
                                            (pct / 100.0).clamp(0.0, 0.999),
                                            line.clone(),
                                        ));
                                    }
                                }
                            }
                            let _ = tx_worker.send(WorkerEvent::Log(line));
                            notifier_worker.wake_throttled();
                            true
                        });
                    }

                    let status = child.wait();
                    // Drain the stderr reader before reporting: it owns the final error
                    // lines, and `Finished` must not reach the UI ahead of them.
                    if let Some(handle) = stderr_handle {
                        let _ = handle.join();
                    }
                    if cancel_flag.load(Ordering::SeqCst) {
                        return;
                    }
                    match status {
                        Ok(s) if s.success() => {
                            let _ = tx_worker.send(WorkerEvent::Finished(
                                id,
                                true,
                                format!("Saved to {}", final_output),
                                Some(final_output),
                            ));
                        }
                        Ok(s) => {
                            let _ = tx_worker.send(WorkerEvent::Finished(
                                id,
                                false,
                                format!("yt-dlp exited with code {:?}", s.code()),
                                None,
                            ));
                        }
                        Err(e) => {
                            let _ =
                                tx_worker.send(WorkerEvent::Finished(id, false, e.to_string(), None));
                        }
                    }
                    notifier_worker.wake_immediate();
                }
                Err(e) => {
                    if cancel_flag.load(Ordering::SeqCst) {
                        return;
                    }
                    let _ = tx_worker.send(WorkerEvent::Log(format!(
                        "[error] Failed to spawn yt-dlp: {} (Ensure yt-dlp & ffmpeg are in PATH)",
                        e
                    )));
                    let _ = tx_worker.send(WorkerEvent::Finished(
                        id,
                        false,
                        "yt-dlp or ffmpeg not found in PATH".to_string(),
                        None,
                    ));
                    notifier_worker.wake_immediate();
                }
            }
        });
    }

    fn poll_events(&mut self, ctx: &egui::Context) {
        while let Ok(ev) = self.rx.try_recv() {
            match ev {
                WorkerEvent::Log(line) => {
                    self.push_log(line);
                }
                WorkerEvent::Extracted(id, meta) => {
                    if let Some(item) = self.active_downloads.iter_mut().find(|i| i.id == id) {
                        item.title = format!("{} ({})", meta.session_title, meta.duration_formatted);
                        item.url = meta.m3u8_url;
                        let active_msg = "Downloading stream via yt-dlp + ffmpeg...".to_string();
                        item.last_status_text = active_msg.clone();
                        if !item.paused {
                            item.status_text = active_msg;
                        }
                    }
                    self.mark_session_dirty();
                }
                WorkerEvent::Progress(id, prog, status) => {
                    if let Some(item) = self.active_downloads.iter_mut().find(|i| i.id == id) {
                        if prog >= 0.0 && prog > item.progress {
                            item.progress = prog;
                        }
                        item.last_status_text = status.clone();
                        if !item.paused {
                            item.status_text = status;
                        }
                    }
                    self.mark_session_dirty();
                }
                WorkerEvent::ResolvedOutput(id, path) => {
                    if let Some(item) = self.active_downloads.iter_mut().find(|i| i.id == id) {
                        item.resolved_output = Some(path);
                    }
                    self.persist_session();
                }
                WorkerEvent::Finished(id, success, msg, saved_path) => {
                    if let Some(pos) = self.active_downloads.iter().position(|i| i.id == id) {
                        let mut item = self.active_downloads.remove(pos);
                        item.progress = if success { 1.0 } else { item.progress };
                        item.status = if success {
                            DownloadStatus::Completed
                        } else {
                            DownloadStatus::Failed
                        };
                        item.saved_file_path = saved_path;
                        item.status_text = msg;
                        self.push_completed(item);
                        // Persist immediately: a crash right after this point must not
                        // restore the job as Active (and re-download it).
                        self.persist_session();
                        self.pump_queue();
                    }
                }
                WorkerEvent::VodPreviewReady {
                    request_id,
                    source_url,
                    meta,
                    thumbnail,
                } => {
                    if request_id == self.preview_request_id {
                        let tex = thumbnail.map(|img| {
                            ctx.load_texture(
                                format!("vod_preview_thumb_{}", request_id),
                                img,
                                egui::TextureOptions::LINEAR,
                            )
                        });
                        self.preview_state = VodPreviewState::Ready(VodPreviewData {
                            source_url: source_url.clone(),
                            meta,
                            thumbnail: tex,
                        });
                        if let VodPreviewState::Ready(data) = &self.preview_state {
                            self.preview_cache.put(&source_url, data.clone());
                        }
                    }
                }
                WorkerEvent::VodPreviewFailed {
                    request_id,
                    source_url,
                    error,
                } => {
                    if request_id == self.preview_request_id {
                        self.preview_state = VodPreviewState::Error {
                            url: source_url,
                            message: error,
                        };
                    }
                }
                WorkerEvent::SeekFrameReady {
                    preview_request_id,
                    frame_request_id,
                    bucket_key,
                    image,
                } => {
                    if preview_request_id == self.preview_request_id {
                        let tex = ctx.load_texture(
                            format!("seek_frame_{}_{}", preview_request_id, bucket_key),
                            image,
                            egui::TextureOptions::LINEAR,
                        );
                        if let Some(pos) = self
                            .trim_frame_cache
                            .iter()
                            .position(|c| c.bucket_key == bucket_key)
                        {
                            self.trim_frame_cache.remove(pos);
                        }
                        if self.trim_frame_cache.len() >= 64 {
                            self.trim_frame_cache.pop_front();
                        }
                        self.trim_frame_cache.push_back(CachedSeekFrame {
                            bucket_key,
                            texture: tex.clone(),
                        });
                        if frame_request_id == self.trim_frame_req_id {
                            self.trim_last_displayed_frame = Some(tex);
                            self.trim_frame_loading = false;
                        }
                    }
                }
                WorkerEvent::SeekFrameFailed {
                    preview_request_id,
                    frame_request_id,
                } => {
                    if preview_request_id == self.preview_request_id
                        && frame_request_id == self.trim_frame_req_id
                    {
                        self.trim_frame_loading = false;
                    }
                }
                WorkerEvent::UpdateChecked(result) => match result {
                    Ok(Some(info)) => {
                        self.update_state = UpdateState::Available(info);
                    }
                    Ok(None) => {
                        self.update_state = UpdateState::UpToDate(APP_VERSION.to_string());
                    }
                    Err(e) => {
                        self.update_state = UpdateState::Error(e);
                    }
                },
                WorkerEvent::UpdateProgress {
                    tag_name,
                    asset_name,
                    downloaded,
                    total,
                } => {
                    self.update_state = UpdateState::Downloading {
                        tag_name,
                        asset_name,
                        downloaded,
                        total,
                    };
                }
                WorkerEvent::UpdateReadyToRestart(tag_name) => {
                    self.update_state = UpdateState::Installing(tag_name);
                    self.persist_config();
                    self.should_exit_for_update = true;
                }
                WorkerEvent::UpdateFailed(err) => {
                    self.update_state = UpdateState::Error(err);
                }
                WorkerEvent::DependencyPhase(phase) => {
                    let became_ready = !matches!(self.dependency_phase, BootstrapPhase::Ready { .. })
                        && matches!(phase, BootstrapPhase::Ready { .. });
                    self.dependency_phase = phase;
                    if became_ready && self.preview_waiting_for_tools {
                        self.preview_waiting_for_tools = false;
                        if let VodPreviewState::Error { url, .. } = &self.preview_state {
                            let url = url.clone();
                            self.trigger_vod_preview(url);
                        }
                    }
                }
                WorkerEvent::ChannelPolled(result) => {
                    self.handle_channel_result(result);
                    if matches!(self.dependency_phase, BootstrapPhase::Ready { .. }) {
                        self.pump_queue();
                    }
                }
                WorkerEvent::ChannelPollDone => {
                    self.channel_poll_inflight = false;
                    self.save_channels_state();
                }
            }
        }
    }
}

impl eframe::App for FiveKdApp {
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.cancel_inflight_seek_frame();
        // Kill every live yt-dlp/ffmpeg tree before saving: a surviving child keeps its
        // `.part` files locked and would leave the job as Active in session.json.
        for item in &self.active_downloads {
            item.cancel_flag.store(true, Ordering::SeqCst);
            item.pause_flag.store(false, Ordering::SeqCst);
            if let Ok(guard) = item.child_pid.lock() {
                if let Some(pid) = *guard {
                    kill_process_tree_by_pid(pid);
                }
            }
        }
        self.persist_session();
        self.persist_config();
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_events(ctx);

        if matches!(self.dependency_phase, BootstrapPhase::Ready { .. }) {
            self.pump_queue();
        }
        if self.session_dirty && self.last_session_save.elapsed() >= Duration::from_secs(2) {
            self.persist_session();
        }
        let has_enabled_channels = self
            .channels_state
            .channels
            .iter()
            .any(|channel| channel.enabled);
        // Background polling only runs while auto-archive is on; "Check now" calls
        // `start_channel_poll` directly and is unaffected.
        if !self.channel_poll_inflight && has_enabled_channels && self.auto_archive_enabled {
            let interval = self.channel_poll_seconds.clamp(120, 86_400);
            let due = self
                .last_channel_poll
                .is_none_or(|last| last.elapsed() >= Duration::from_secs(interval));
            if due {
                self.start_channel_poll();
            } else if let Some(last) = self.last_channel_poll {
                let remaining = interval.saturating_sub(last.elapsed().as_secs());
                ctx.request_repaint_after(Duration::from_secs(remaining.max(1)));
            }
        } else if self.channel_poll_inflight {
            ctx.request_repaint_after(Duration::from_secs(2));
        }

        if self.should_exit_for_update {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }

        // Sync cached count headers only when lengths change
        self.count_labels.sync(
            self.active_downloads.len(),
            self.completed_downloads.len(),
            self.terminal_logs.len(),
            self.channels_state.channels.len(),
        );

        // Only mutate zoom factor when user changes zoom (zero overhead on steady frames)
        if self.zoom_percent != self.applied_zoom_percent {
            ctx.set_zoom_factor(self.zoom_percent as f32 / 100.0);
            self.applied_zoom_percent = self.zoom_percent;
            self.zoom_label = format!("{}%", self.zoom_percent);
        }

        // Expire transient paste feedback cleanly without continuous polling
        if let Some((_, created_at)) = &self.paste_notice {
            if created_at.elapsed() >= Duration::from_secs(2) {
                self.paste_notice = None;
            }
        }

        // Expire keyboard-nudge frame preview popover cleanly
        if let Some(until) = self.trim_preview_until {
            if Instant::now() >= until {
                self.trim_preview_until = None;
            }
        }

        // Fire debounced seek frame extraction when scrubbing settles
        if let Some((target_secs, scheduled_at)) = self.trim_frame_pending {
            if scheduled_at.elapsed() >= Duration::from_millis(135) {
                let dur = match &self.preview_state {
                    VodPreviewState::Ready(d) => d.meta.duration_secs.unwrap_or(0.0),
                    _ => 0.0,
                };
                if dur > 0.5 {
                    self.spawn_seek_frame_fetch(target_secs, dur);
                } else {
                    self.trim_frame_pending = None;
                }
            }
        }

        // Debounced auto-preview when user edits or pastes a Kick VOD/Clip URL
        let current_url_trimmed = self.url_input.trim().to_string();
        if current_url_trimmed != self.last_observed_url {
            self.last_observed_url = current_url_trimmed.clone();
            if current_url_trimmed.is_empty() {
                self.dismiss_vod_preview();
            } else if looks_like_supported_preview_url(&current_url_trimmed) {
                self.pending_preview_url = Some((current_url_trimmed, Instant::now()));
                ctx.request_repaint_after(Duration::from_millis(450));
            } else {
                self.dismiss_vod_preview();
            }
        }
        if let Some((pending_url, scheduled_at)) = &self.pending_preview_url {
            if scheduled_at.elapsed() >= Duration::from_millis(420) {
                let to_fetch = pending_url.clone();
                self.trigger_vod_preview(to_fetch);
            }
        }

        // Left Navigation Rail (#000000 with subtle hairline divider & footer zoom controls)
        self.render_sidebar(ctx);

        // Main Content Canvas (#000000)
        egui::CentralPanel::default()
            .frame(
                egui::Frame::none()
                    .fill(BG_CANVAS)
                    .inner_margin(egui::Margin::symmetric(28.0, 24.0)),
            )
            .show(ctx, |ui| {
                self.render_update_banner(ui);

                match self.current_tab {
                    Tab::Downloads => self.render_downloads_tab(ctx, ui),
                    Tab::Channels => self.render_channels_tab(ui),
                    Tab::Terminal => self.render_terminal_tab(ui),
                    Tab::Completed => self.render_completed_tab(ui),
                    Tab::About => self.render_about_tab(ui),
                }
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn partial_output_bytes_counts_split_stream_fragments() {
        let dir = std::env::temp_dir().join(format!(
            "5kd_partial_bytes_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        std::fs::create_dir_all(&dir).expect("mkdir");
        let output = dir.join("vod.mkv");
        std::fs::write(&output, b"merged").expect("write final");
        std::fs::write(dir.join("vod.mkv.f137.mp4.part"), vec![0u8; 100]).expect("write part");
        std::fs::write(dir.join("vod.f140.m4a.part"), vec![0u8; 50]).expect("write stem part");
        std::fs::write(dir.join("other.bin.part"), vec![0u8; 999]).expect("write other");

        let total = partial_output_bytes(&output);

        assert_eq!(total, Some(150));
        assert!(has_partial_output(&output));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn partial_output_bytes_ignores_completed_file() {
        let dir = std::env::temp_dir().join(format!(
            "5kd_partial_none_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        std::fs::create_dir_all(&dir).expect("mkdir");
        let output = dir.join("vod.mkv");
        std::fs::write(&output, b"merged").expect("write final");

        assert_eq!(partial_output_bytes(&output), None);
        assert!(!has_partial_output(&output));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
