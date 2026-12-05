use serde::{Deserialize, Serialize};
use std::env;
use std::fs;
use std::path::PathBuf;

#[derive(PartialEq, Eq, Clone, Copy, Debug)]
pub enum Resolution {
    R1080p60,
    R1080p,
    R720p60,
    R720p,
    R480p,
    R360p,
    AudioOnly,
}

impl Resolution {
    pub const ALL: [Resolution; 7] = [
        Resolution::R1080p60,
        Resolution::R1080p,
        Resolution::R720p60,
        Resolution::R720p,
        Resolution::R480p,
        Resolution::R360p,
        Resolution::AudioOnly,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Resolution::R1080p60 => "1080p60 (Source)",
            Resolution::R1080p => "1080p",
            Resolution::R720p60 => "720p60",
            Resolution::R720p => "720p",
            Resolution::R480p => "480p",
            Resolution::R360p => "360p",
            Resolution::AudioOnly => "Audio Only",
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            Resolution::R1080p60 => "1080p60",
            Resolution::R1080p => "1080p",
            Resolution::R720p60 => "720p60",
            Resolution::R720p => "720p",
            Resolution::R480p => "480p",
            Resolution::R360p => "360p",
            Resolution::AudioOnly => "Audio",
        }
    }

    pub fn from_short_label(s: &str) -> Self {
        match s {
            "1080p" => Resolution::R1080p,
            "720p60" => Resolution::R720p60,
            "720p" => Resolution::R720p,
            "480p" => Resolution::R480p,
            "360p" => Resolution::R360p,
            "Audio" => Resolution::AudioOnly,
            _ => Resolution::R1080p60,
        }
    }

    pub fn ytdlp_format(self) -> &'static str {
        match self {
            Resolution::R1080p60 => {
                "bestvideo[height<=1080][fps<=60]+bestaudio/best[height<=1080][fps<=60]/best"
            }
            Resolution::R1080p => "bestvideo[height<=1080]+bestaudio/best[height<=1080]/best",
            Resolution::R720p60 => {
                "bestvideo[height<=720][fps<=60]+bestaudio/best[height<=720][fps<=60]/best"
            }
            Resolution::R720p => "bestvideo[height<=720]+bestaudio/best[height<=720]/best",
            Resolution::R480p => "bestvideo[height<=480]+bestaudio/best[height<=480]/best",
            Resolution::R360p => "bestvideo[height<=360]+bestaudio/best[height<=360]/best",
            Resolution::AudioOnly => "bestaudio/best",
        }
    }
}

#[derive(PartialEq, Eq, Clone, Copy, Debug)]
pub enum ContainerExt {
    Mkv,
    Mp4,
    Ts,
}

impl ContainerExt {
    pub const ALL: [ContainerExt; 3] = [ContainerExt::Mkv, ContainerExt::Mp4, ContainerExt::Ts];

    pub fn as_str(self) -> &'static str {
        match self {
            ContainerExt::Mkv => "mkv",
            ContainerExt::Mp4 => "mp4",
            ContainerExt::Ts => "ts",
        }
    }

    pub fn dot_upper(self) -> &'static str {
        match self {
            ContainerExt::Mkv => ".MKV",
            ContainerExt::Mp4 => ".MP4",
            ContainerExt::Ts => ".TS",
        }
    }

    pub fn upper(self) -> &'static str {
        match self {
            ContainerExt::Mkv => "MKV",
            ContainerExt::Mp4 => "MP4",
            ContainerExt::Ts => "TS",
        }
    }

    pub fn from_str(s: &str) -> Self {
        match s.to_ascii_lowercase().as_str() {
            "mp4" => ContainerExt::Mp4,
            "ts" => ContainerExt::Ts,
            _ => ContainerExt::Mkv,
        }
    }
}

fn default_zoom_percent() -> u32 {
    100
}

fn default_check_updates() -> bool {
    true
}

fn default_auto_archive() -> bool {
    true
}

fn default_auto_resume() -> bool {
    true
}

fn default_channel_poll_seconds() -> u64 {
    300
}

/// Persistent user configuration saved across app restarts.
#[derive(Serialize, Deserialize)]
pub struct AppConfig {
    #[serde(default)]
    pub output_path: String,
    #[serde(default = "default_zoom_percent")]
    pub zoom_percent: u32,
    #[serde(default)]
    pub resolution: String,
    #[serde(default)]
    pub container_ext: String,
    #[serde(default = "default_check_updates")]
    pub check_updates_on_launch: bool,
    #[serde(default)]
    pub github_repo: String,
    #[serde(default = "default_auto_resume")]
    pub auto_resume: bool,
    #[serde(default = "default_auto_archive")]
    pub auto_archive_enabled: bool,
    #[serde(default = "default_channel_poll_seconds")]
    pub channel_poll_seconds: u64,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            output_path: String::new(),
            zoom_percent: 100,
            resolution: "1080p60".to_string(),
            container_ext: "mkv".to_string(),
            check_updates_on_launch: true,
            github_repo: String::new(),
            auto_resume: true,
            auto_archive_enabled: true,
            channel_poll_seconds: default_channel_poll_seconds(),
        }
    }
}

pub fn config_file_path() -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        if let Some(appdata) = env::var_os("APPDATA").or_else(|| env::var_os("LOCALAPPDATA")) {
            return Some(PathBuf::from(appdata).join("5KD").join("config.json"));
        }
    }
    #[cfg(target_os = "macos")]
    {
        if let Some(home) = env::var_os("HOME") {
            return Some(
                PathBuf::from(home)
                    .join("Library")
                    .join("Application Support")
                    .join("5KD")
                    .join("config.json"),
            );
        }
    }
    #[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
    {
        if let Some(xdg) = env::var_os("XDG_CONFIG_HOME") {
            return Some(PathBuf::from(xdg).join("5kd").join("config.json"));
        }
        if let Some(home) = env::var_os("HOME") {
            return Some(PathBuf::from(home).join(".config").join("5kd").join("config.json"));
        }
    }
    env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|dir| dir.join("5kd_config.json")))
}

pub fn load_app_config() -> AppConfig {
    let Some(path) = config_file_path() else {
        return AppConfig::default();
    };
    let Ok(bytes) = fs::read(&path) else {
        return AppConfig::default();
    };
    let mut cfg: AppConfig = serde_json::from_slice(&bytes).unwrap_or_default();
    cfg.output_path = cfg.output_path.trim().to_string();
    cfg.zoom_percent = (cfg.zoom_percent.clamp(100, 150) / 10) * 10;
    cfg
}

pub fn save_app_config(cfg: &AppConfig) -> Result<(), String> {
    let path = config_file_path()
        .ok_or_else(|| "Could not determine config file path".to_string())?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| {
            format!(
                "Could not create config directory '{}': {}",
                parent.display(),
                e
            )
        })?;
    }
    let json = serde_json::to_vec_pretty(cfg)
        .map_err(|e| format!("Failed to serialize config: {}", e))?;
    fs::write(&path, json)
        .map_err(|e| format!("Could not write config file '{}': {}", path.display(), e))
}
