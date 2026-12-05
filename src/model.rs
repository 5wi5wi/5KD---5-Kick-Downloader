#[cfg(not(target_os = "android"))]
use eframe::egui::{self, Color32};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
#[cfg(not(target_os = "android"))]
use std::time::{Duration, Instant};

pub const APP_VERSION: &str = env!("FIVEKD_APP_VERSION");
pub const GITHUB_REPO: &str = env!("FIVEKD_GITHUB_REPO");
pub const INSTALLER_ASSET_NAME: &str = env!("FIVEKD_INSTALLER_ASSET");

pub const CHROME_UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";
pub const MAX_TERMINAL_LOGS: usize = 1500;
pub const MAX_COMPLETED_DOWNLOADS: usize = 200;
pub const MAX_QUEUE_ITEMS: usize = 500;

// Refined pure-black palette with 60-30-10 discipline
#[cfg(not(target_os = "android"))]
pub const BG_CANVAS: Color32 = Color32::BLACK; // #000000
#[cfg(not(target_os = "android"))]
pub const BG_SURFACE: Color32 = Color32::from_rgb(13, 14, 16); // #0D0E10
#[cfg(not(target_os = "android"))]
pub const BG_ELEVATED: Color32 = Color32::from_rgb(21, 23, 26); // #15171A
#[cfg(not(target_os = "android"))]
pub const BORDER_SUBTLE: Color32 = Color32::from_rgb(31, 35, 40); // #1F2328
#[cfg(not(target_os = "android"))]
pub const BORDER_HOVER: Color32 = Color32::from_rgb(46, 52, 60); // #2E343C
#[cfg(not(target_os = "android"))]
pub const TEXT_PRIMARY: Color32 = Color32::from_rgb(244, 246, 248); // #F4F6F8
#[cfg(not(target_os = "android"))]
pub const TEXT_MUTED: Color32 = Color32::from_rgb(139, 148, 158); // #8B949E
#[cfg(not(target_os = "android"))]
pub const ACCENT_GREEN: Color32 = Color32::from_rgb(0, 231, 1); // #00E701
#[cfg(not(target_os = "android"))]
pub const ACCENT_TINT: Color32 = Color32::from_rgb(0, 22, 3); // Subtle active green tint
#[cfg(not(target_os = "android"))]
pub const ACCENT_HOVER_BG: Color32 = Color32::from_rgb(6, 26, 8);
#[cfg(not(target_os = "android"))]
pub const STATUS_FAILED: Color32 = Color32::from_rgb(248, 113, 113); // #F87171
#[cfg(not(target_os = "android"))]
pub const STATUS_CANCELED: Color32 = Color32::from_rgb(251, 191, 36); // #FBBF24

// Shared corner-radius tokens
pub const RADIUS_TRACK: f32 = 4.0;
pub const RADIUS_CONTROL: f32 = 7.0;
pub const RADIUS_CARD: f32 = 10.0;

#[cfg(not(target_os = "android"))]
#[derive(PartialEq, Eq, Clone, Copy)]
pub enum Tab {
    Downloads,
    Channels,
    Terminal,
    Completed,
    About,
}

#[derive(Clone)]
pub struct StreamVariantMeta {
    pub label: String,
    pub height: u32,
    pub fps: Option<f64>,
    pub bandwidth_bps: u64,
}

#[derive(Clone)]
pub struct HlsSegmentEntry {
    pub start_secs: f64,
    pub duration_secs: f64,
    pub url: String,
}

#[derive(Clone)]
pub struct ExtractedVodMeta {
    pub m3u8_url: String,
    pub channel_slug: String,
    pub session_title: String,
    pub duration_formatted: String,
    pub duration_secs: Option<f64>,
    pub source_type: String,
    pub thumbnail_url: Option<String>,
    pub published_at: Option<String>,
    pub category: Option<String>,
    pub views: Option<u64>,
    pub is_clip: bool,
    pub variants: Vec<StreamVariantMeta>,
    pub preview_stream_url: Option<String>,
    pub preview_segments: Arc<Vec<HlsSegmentEntry>>,
}

#[cfg(not(target_os = "android"))]
#[derive(PartialEq, Eq, Clone, Copy)]
pub enum TrimHandle {
    Start,
    End,
}

#[cfg(not(target_os = "android"))]
pub struct CachedSeekFrame {
    pub bucket_key: u64,
    pub texture: egui::TextureHandle,
}

#[derive(Clone)]
#[cfg(not(target_os = "android"))]
pub struct VodPreviewData {
    pub source_url: String,
    pub meta: ExtractedVodMeta,
    pub thumbnail: Option<egui::TextureHandle>,
}

#[cfg(not(target_os = "android"))]
pub enum VodPreviewState {
    Idle,
    Loading {
        url: String,
    },
    Ready(VodPreviewData),
    Error {
        url: String,
        message: String,
    },
}

#[derive(PartialEq, Eq, Clone, Copy, Debug, Default, serde::Serialize, serde::Deserialize)]
pub enum DownloadStatus {
    #[default]
    Queued,
    Active,
    Interrupted,
    Completed,
    Failed,
    Canceled,
}

impl DownloadStatus {
    pub fn label(self) -> &'static str {
        match self {
            DownloadStatus::Queued => "Queued",
            DownloadStatus::Active => "Downloading",
            DownloadStatus::Interrupted => "Interrupted",
            DownloadStatus::Completed => "Completed",
            DownloadStatus::Failed => "Failed",
            DownloadStatus::Canceled => "Canceled",
        }
    }

    #[cfg(not(target_os = "android"))]
    pub fn color(self) -> Color32 {
        match self {
            DownloadStatus::Active | DownloadStatus::Completed => ACCENT_GREEN,
            DownloadStatus::Queued => TEXT_MUTED,
            DownloadStatus::Interrupted | DownloadStatus::Canceled => STATUS_CANCELED,
            DownloadStatus::Failed => STATUS_FAILED,
        }
    }
}

#[derive(Clone)]
pub struct DownloadItem {
    pub id: usize,
    pub title: String,
    pub url: String,
    pub source_url: String,
    pub output_path: String,
    pub saved_file_path: Option<String>,
    pub resolved_output: Option<String>,
    pub specs: String,
    pub progress: f32,
    pub status_text: String,
    pub last_status_text: String,
    pub status: DownloadStatus,
    pub paused: bool,
    pub start_requested: bool,
    pub start_time: String,
    pub end_time: String,
    pub resolution: crate::config::Resolution,
    pub container_ext: crate::config::ContainerExt,
    pub prefetched_meta: Option<ExtractedVodMeta>,
    pub pause_flag: Arc<AtomicBool>,
    pub cancel_flag: Arc<AtomicBool>,
    pub child_pid: Arc<Mutex<Option<u32>>>,
}

#[derive(Clone)]
pub struct UpdateReleaseInfo {
    pub tag_name: String,
    pub asset_name: String,
    pub download_url: String,
    pub expected_sha256: String,
    pub asset_size: u64,
    pub release_notes: String,
}

#[derive(Clone)]
pub enum UpdateState {
    Idle,
    Checking,
    UpToDate(String),
    Available(UpdateReleaseInfo),
    Downloading {
        tag_name: String,
        asset_name: String,
        downloaded: u64,
        total: u64,
    },
    Installing(String),
    Error(String),
}

pub enum WorkerEvent {
    Log(String),
    Extracted(usize, ExtractedVodMeta),
    Progress(usize, f32, String),
    Finished(usize, bool, String, Option<String>),
    ResolvedOutput(usize, String),
    #[cfg(not(target_os = "android"))]
    VodPreviewReady {
        request_id: u64,
        source_url: String,
        meta: ExtractedVodMeta,
        thumbnail: Option<egui::ColorImage>,
    },
    #[cfg(not(target_os = "android"))]
    VodPreviewFailed {
        request_id: u64,
        source_url: String,
        error: String,
    },
    #[cfg(not(target_os = "android"))]
    SeekFrameReady {
        preview_request_id: u64,
        frame_request_id: u64,
        bucket_key: u64,
        image: egui::ColorImage,
    },
    #[cfg(not(target_os = "android"))]
    SeekFrameFailed {
        preview_request_id: u64,
        frame_request_id: u64,
    },
    UpdateChecked(Result<Option<UpdateReleaseInfo>, String>),
    UpdateProgress {
        tag_name: String,
        asset_name: String,
        downloaded: u64,
        total: u64,
    },
    UpdateReadyToRestart(String),
    UpdateFailed(String),
    DependencyPhase(crate::deps::BootstrapPhase),
    #[cfg(not(target_os = "android"))]
    ChannelPolled(crate::channels::ChannelPollResult),
    #[cfg(not(target_os = "android"))]
    ChannelPollDone,
}

/// Event-driven UI wakeup handle: keeps idle CPU/GPU at 0% while throttling rapid worker output.
#[cfg(not(target_os = "android"))]
#[derive(Clone)]
pub struct UiNotifier {
    ctx: egui::Context,
    last_repaint: Arc<Mutex<Instant>>,
}

#[cfg(not(target_os = "android"))]
impl UiNotifier {
    pub fn new(ctx: egui::Context) -> Self {
        let initial = Instant::now()
            .checked_sub(Duration::from_secs(1))
            .unwrap_or_else(Instant::now);
        Self {
            ctx,
            last_repaint: Arc::new(Mutex::new(initial)),
        }
    }

    pub fn wake_immediate(&self) {
        if let Ok(mut guard) = self.last_repaint.lock() {
            *guard = Instant::now();
        }
        self.ctx.request_repaint();
    }

    pub fn wake_throttled(&self) {
        let min_interval = Duration::from_millis(50);
        let should_now = if let Ok(mut guard) = self.last_repaint.lock() {
            if guard.elapsed() >= min_interval {
                *guard = Instant::now();
                true
            } else {
                false
            }
        } else {
            true
        };
        if should_now {
            self.ctx.request_repaint();
        } else {
            self.ctx.request_repaint_after(min_interval);
        }
    }
}
