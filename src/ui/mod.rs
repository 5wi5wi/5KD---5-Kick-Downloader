mod preview;
mod tabs;
pub mod widgets;

use eframe::egui::{self, Rounding, Stroke, Vec2};
use std::collections::VecDeque;
#[cfg(unix)]
use std::os::unix::process::CommandExt as UnixCommandExt;
#[cfg(target_os = "windows")]
use std::os::windows::process::CommandExt;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use crate::config::{load_app_config, save_app_config, AppConfig, ContainerExt, Resolution};
use crate::extract::{
    build_output_filepath, extract_kick_vod, looks_like_supported_preview_url,
};
use crate::model::{
    CachedSeekFrame, DownloadItem, DownloadStatus, Tab, TrimHandle, UiNotifier, UpdateReleaseInfo,
    UpdateState, VodPreviewData, VodPreviewState, WorkerEvent, ACCENT_GREEN, ACCENT_HOVER_BG,
    ACCENT_TINT, APP_VERSION, BG_CANVAS, BG_ELEVATED, BG_SURFACE, BORDER_HOVER, BORDER_SUBTLE,
    CHROME_UA, GITHUB_REPO, MAX_COMPLETED_DOWNLOADS, MAX_TERMINAL_LOGS, TEXT_MUTED, TEXT_PRIMARY,
};
use crate::probe::{
    compute_ffmpeg_progress, parse_ffmpeg_header_duration, parse_ffmpeg_header_fps,
    probe_stream_for_progress, read_cr_lf_lines,
};
#[cfg(target_os = "windows")]
use crate::process::CREATE_NO_WINDOW;
use crate::process::{kill_process_tree_by_pid, set_process_tree_paused, spawn_worker};
use crate::updater::{
    check_github_latest_release, cleanup_leftover_update_files,
    cleanup_leftover_update_files_async, download_and_install_update,
};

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
}

impl CachedCountLabels {
    fn new(active: usize, completed: usize, logs: usize) -> Self {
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
        }
    }

    fn sync(&mut self, active: usize, completed: usize, logs: usize) {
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
    pub(crate) preview_request_id: u64,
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
        visuals.window_stroke = Stroke::new(1.0, BORDER_HOVER);
        visuals.window_rounding = Rounding::same(8.0);
        visuals.extreme_bg_color = BG_ELEVATED;
        visuals.faint_bg_color = BG_SURFACE;
        visuals.selection.bg_fill = ACCENT_TINT;
        visuals.selection.stroke = Stroke::new(1.25, ACCENT_GREEN);
        visuals.hyperlink_color = ACCENT_GREEN;
        visuals.override_text_color = Some(TEXT_PRIMARY);

        // Calm, modern interactive widget states
        visuals.widgets.noninteractive.bg_fill = BG_SURFACE;
        visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, BORDER_SUBTLE);
        visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, TEXT_MUTED);
        visuals.widgets.noninteractive.rounding = Rounding::same(6.0);

        visuals.widgets.inactive.bg_fill = BG_ELEVATED;
        visuals.widgets.inactive.weak_bg_fill = BG_ELEVATED;
        visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, BORDER_SUBTLE);
        visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, TEXT_PRIMARY);
        visuals.widgets.inactive.rounding = Rounding::same(6.0);

        visuals.widgets.hovered.bg_fill = BG_ELEVATED;
        visuals.widgets.hovered.weak_bg_fill = BG_ELEVATED;
        visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, ACCENT_GREEN);
        visuals.widgets.hovered.fg_stroke = Stroke::new(1.0, TEXT_PRIMARY);
        visuals.widgets.hovered.rounding = Rounding::same(6.0);

        visuals.widgets.active.bg_fill = ACCENT_HOVER_BG;
        visuals.widgets.active.weak_bg_fill = ACCENT_HOVER_BG;
        visuals.widgets.active.bg_stroke = Stroke::new(1.25, ACCENT_GREEN);
        visuals.widgets.active.fg_stroke = Stroke::new(1.0, ACCENT_GREEN);
        visuals.widgets.active.rounding = Rounding::same(6.0);

        visuals.widgets.open.bg_fill = BG_ELEVATED;
        visuals.widgets.open.weak_bg_fill = BG_ELEVATED;
        visuals.widgets.open.bg_stroke = Stroke::new(1.25, ACCENT_GREEN);
        visuals.widgets.open.fg_stroke = Stroke::new(1.0, ACCENT_GREEN);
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
        let mut app = Self {
            current_tab: Tab::Downloads,
            zoom_percent: cfg.zoom_percent,
            applied_zoom_percent: 0, // Applies saved zoom_percent on the very first frame
            zoom_label: format!("{}%", cfg.zoom_percent),
            count_labels: CachedCountLabels::new(0, 0, initial_logs_len),
            url_input: String::new(),
            start_time: String::new(),
            end_time: String::new(),
            resolution: Resolution::from_short_label(&cfg.resolution),
            container_ext: ContainerExt::from_str(&cfg.container_ext),
            output_path: cfg.output_path,
            paste_notice: None,
            preview_state: VodPreviewState::Idle,
            preview_request_id: 0,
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

        app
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
            item.status = DownloadStatus::Canceled;
            item.status_text = "Canceled by user".to_string();
            self.push_completed(item);
        }
    }

    pub(crate) fn start_download(&mut self) {
        let raw_url = self.url_input.trim().to_string();
        if raw_url.is_empty() || !self.has_chosen_folder() {
            return;
        }

        let prefetched_meta = match &self.preview_state {
            VodPreviewState::Ready(data) if data.source_url == raw_url => Some(data.meta.clone()),
            _ => None,
        };

        let id = self.next_id;
        self.next_id += 1;

        let start_t = self.start_time.trim().to_string();
        let end_t = self.end_time.trim().to_string();
        let res = self.resolution;
        let ext = self.container_ext;
        let custom_out = self.output_path.trim().to_string();

        let pause_flag = Arc::new(AtomicBool::new(false));
        let cancel_flag = Arc::new(AtomicBool::new(false));
        let child_pid = Arc::new(Mutex::new(None));

        let initial_title = prefetched_meta
            .as_ref()
            .map(|m| format!("{} ({})", m.session_title, m.duration_formatted))
            .unwrap_or_else(|| format!("Extracting VOD: {}", raw_url));
        let initial_status = if prefetched_meta.is_some() {
            "Preparing stream via yt-dlp + ffmpeg...".to_string()
        } else {
            "Extracting Master M3U8 URL from Kick...".to_string()
        };

        let item = DownloadItem {
            id,
            title: initial_title,
            url: raw_url.clone(),
            output_path: custom_out.clone(),
            saved_file_path: None,
            specs: format!("{} · {}", res.short_label(), ext.upper()),
            progress: 0.0,
            status_text: initial_status.clone(),
            last_status_text: initial_status,
            status: DownloadStatus::Active,
            paused: false,
            pause_flag: pause_flag.clone(),
            cancel_flag: cancel_flag.clone(),
            child_pid: child_pid.clone(),
        };

        self.active_downloads.insert(0, item);
        self.url_input.clear();
        self.last_observed_url.clear();
        self.dismiss_vod_preview();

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

            // Pull the VOD/Clip title and make it the name of the output file
            let final_output = build_output_filepath(
                &custom_out,
                &extracted.session_title,
                &extracted.channel_slug,
                ext.as_str(),
            );

            let mut cmd = Command::new("yt-dlp");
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

            if !start_t.is_empty() || !end_t.is_empty() {
                let mut ff_args = String::with_capacity(40);
                ff_args.push_str("ffmpeg_i:");
                if !start_t.is_empty() {
                    ff_args.push_str("-ss ");
                    ff_args.push_str(&start_t);
                }
                if !end_t.is_empty() {
                    if !start_t.is_empty() {
                        ff_args.push(' ');
                    }
                    ff_args.push_str("-to ");
                    ff_args.push_str(&end_t);
                }
                cmd.arg("--downloader-args").arg(ff_args);
            }

            cmd.arg("-o")
                .arg(&final_output)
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

                    if let Some(stderr) = child.stderr.take() {
                        let tx_err = tx_worker.clone();
                        let cancel_err = cancel_flag.clone();
                        let notifier_err = notifier_worker.clone();
                        let tx_err_guard = tx_err.clone();
                        let notifier_err_guard = notifier_err.clone();
                        let mut target_err = progress_target;
                        spawn_worker("download-stderr", tx_err_guard, notifier_err_guard, move || {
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
                        });
                    }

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
                            source_url,
                            meta,
                            thumbnail: tex,
                        });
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
            }
        }
    }
}

impl eframe::App for FiveKdApp {
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.cancel_inflight_seek_frame();
        self.persist_config();
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_events(ctx);

        if self.should_exit_for_update {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }

        // Sync cached count headers only when lengths change
        self.count_labels.sync(
            self.active_downloads.len(),
            self.completed_downloads.len(),
            self.terminal_logs.len(),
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
                    Tab::Terminal => self.render_terminal_tab(ui),
                    Tab::Completed => self.render_completed_tab(ui),
                    Tab::About => self.render_about_tab(ui),
                }
            });
    }
}
