use std::env;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::config::config_file_path;

const FFMPEG_RELEASE_TAG: &str = "b6.1.1";

/// External command-line tools managed by the app.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Tool {
    YtDlp,
    Ffmpeg,
    Ffprobe,
}

impl Tool {
    pub const ALL: [Tool; 3] = [Tool::YtDlp, Tool::Ffmpeg, Tool::Ffprobe];

    pub fn name(self) -> &'static str {
        match self {
            Tool::YtDlp => "yt-dlp",
            Tool::Ffmpeg => "ffmpeg",
            Tool::Ffprobe => "ffprobe",
        }
    }

    pub fn file_name(self) -> &'static str {
        if cfg!(target_os = "windows") {
            match self {
                Tool::YtDlp => "yt-dlp.exe",
                Tool::Ffmpeg => "ffmpeg.exe",
                Tool::Ffprobe => "ffprobe.exe",
            }
        } else {
            self.name()
        }
    }

    fn download_url(self) -> Option<String> {
        let asset = asset_name(self, env::consts::OS, env::consts::ARCH)?;
        let base = match self {
            Tool::YtDlp => {
                return Some(format!(
                    "https://github.com/yt-dlp/yt-dlp/releases/latest/download/{}",
                    asset
                ))
            }
            Tool::Ffmpeg | Tool::Ffprobe => format!(
                "https://github.com/eugeneware/ffmpeg-static/releases/download/{}/{}",
                FFMPEG_RELEASE_TAG, asset
            ),
        };
        Some(base)
    }
}

/// Progress and status shown while tools are being resolved or installed.
#[derive(Clone, Debug, PartialEq)]
pub enum BootstrapPhase {
    Unknown,
    Checking,
    Installing {
        tool: Tool,
        progress: f32,
        status: String,
    },
    Ready {
        managed: bool,
    },
    Failed {
        message: String,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub enum BootstrapEvent {
    Phase(BootstrapPhase),
    Log(String),
}

/// Absolute paths used by every shell-out in the app.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolPaths {
    pub yt_dlp: PathBuf,
    pub ffmpeg: PathBuf,
    pub ffprobe: PathBuf,
}

impl ToolPaths {
    /// True when at least one resolved tool came from the app-managed folder.
    pub fn uses_managed(&self) -> bool {
        let Some(dir) = managed_bin_dir() else {
            return false;
        };
        [&self.yt_dlp, &self.ffmpeg, &self.ffprobe]
            .iter()
            .any(|path| path.parent() == Some(dir.as_path()))
    }
}

/// App data folder that holds config, session state, and managed binaries.
pub fn app_data_dir() -> Option<PathBuf> {
    config_file_path().and_then(|path| path.parent().map(Path::to_path_buf))
}

pub fn managed_bin_dir() -> Option<PathBuf> {
    app_data_dir().map(|dir| dir.join("bin"))
}

/// Resolve a tool from the managed folder first, then the system PATH.
pub fn resolve_tool(tool: Tool) -> Option<PathBuf> {
    let managed = managed_bin_dir();
    resolve_from(tool, managed.as_deref(), env::var_os("PATH").as_deref())
}

/// Path passed to `Command::new`. Falls back to the bare name when unresolved.
pub fn tool_path(tool: Tool) -> PathBuf {
    resolve_tool(tool).unwrap_or_else(|| PathBuf::from(tool.file_name()))
}

pub fn tool_command(tool: Tool) -> Command {
    Command::new(tool_path(tool))
}

pub fn resolve_all() -> Result<ToolPaths, String> {
    let mut missing = Vec::new();
    let paths = Tool::ALL.map(|tool| {
        let path = resolve_tool(tool);
        if path.is_none() {
            missing.push(tool.name());
        }
        path
    });
    match (paths[0].clone(), paths[1].clone(), paths[2].clone()) {
        (Some(yt_dlp), Some(ffmpeg), Some(ffprobe)) => Ok(ToolPaths {
            yt_dlp,
            ffmpeg,
            ffprobe,
        }),
        _ => Err(format!(
            "missing required tools: {}",
            missing.join(", ")
        )),
    }
}

fn resolve_from(tool: Tool, managed_dir: Option<&Path>, path_var: Option<&std::ffi::OsStr>) -> Option<PathBuf> {
    if let Some(dir) = managed_dir {
        let candidate = dir.join(tool.file_name());
        if is_non_empty_file(&candidate) {
            return Some(candidate);
        }
    }
    let path_var = path_var?;
    env::split_paths(path_var)
        .map(|dir| dir.join(tool.file_name()))
        .find(|candidate| is_non_empty_file(candidate))
}

fn is_non_empty_file(path: &Path) -> bool {
    fs::metadata(path)
        .map(|m| m.is_file() && m.len() > 0)
        .unwrap_or(false)
}

fn asset_name(tool: Tool, os: &str, arch: &str) -> Option<&'static str> {
    match (tool, os, arch) {
        (Tool::YtDlp, "windows", _) => Some("yt-dlp.exe"),
        (Tool::YtDlp, "macos", _) => Some("yt-dlp_macos"),
        (Tool::YtDlp, "linux", "aarch64") => Some("yt-dlp_linux_aarch64"),
        (Tool::YtDlp, "linux", _) => Some("yt-dlp_linux"),
        (Tool::Ffmpeg, "windows", _) => Some("ffmpeg-win32-x64"),
        (Tool::Ffmpeg, "macos", "aarch64") => Some("ffmpeg-darwin-arm64"),
        (Tool::Ffmpeg, "macos", _) => Some("ffmpeg-darwin-x64"),
        (Tool::Ffmpeg, "linux", "aarch64") => Some("ffmpeg-linux-arm64"),
        (Tool::Ffmpeg, "linux", _) => Some("ffmpeg-linux-x64"),
        (Tool::Ffprobe, "windows", _) => Some("ffprobe-win32-x64"),
        (Tool::Ffprobe, "macos", "aarch64") => Some("ffprobe-darwin-arm64"),
        (Tool::Ffprobe, "macos", _) => Some("ffprobe-darwin-x64"),
        (Tool::Ffprobe, "linux", "aarch64") => Some("ffprobe-linux-arm64"),
        (Tool::Ffprobe, "linux", _) => Some("ffprobe-linux-x64"),
        _ => None,
    }
}

/// Resolve every tool, downloading any missing ones into the managed folder.
/// Returns whether any managed binary was used.
pub fn bootstrap_tools(mut emit: impl FnMut(BootstrapEvent)) -> Result<bool, String> {
    emit(BootstrapEvent::Phase(BootstrapPhase::Checking));
    let missing: Vec<Tool> = Tool::ALL
        .into_iter()
        .filter(|tool| resolve_tool(*tool).is_none())
        .collect();

    if missing.is_empty() {
        let managed = resolve_all().map(|p| p.uses_managed()).unwrap_or(false);
        emit(BootstrapEvent::Log(
            "[deps] All tools found on system PATH.".to_string(),
        ));
        emit(BootstrapEvent::Phase(BootstrapPhase::Ready { managed }));
        return Ok(managed);
    }

    let bin_dir = managed_bin_dir().ok_or_else(|| "Could not determine app data folder".to_string())?;
    fs::create_dir_all(&bin_dir)
        .map_err(|e| format!("Cannot create tool folder '{}': {}", bin_dir.display(), e))?;

    emit(BootstrapEvent::Log(format!(
        "[deps] Installing missing tools: {}",
        missing.iter().map(|t| t.name()).collect::<Vec<_>>().join(", ")
    )));

    for tool in missing {
        install_tool(tool, &bin_dir, &mut emit)?;
    }

    let paths = resolve_all()?;
    emit(BootstrapEvent::Log(format!(
        "[deps] yt-dlp: {}",
        paths.yt_dlp.display()
    )));
    emit(BootstrapEvent::Log(format!(
        "[deps] ffmpeg: {}",
        paths.ffmpeg.display()
    )));
    emit(BootstrapEvent::Log(format!(
        "[deps] ffprobe: {}",
        paths.ffprobe.display()
    )));
    let managed = paths.uses_managed();
    emit(BootstrapEvent::Phase(BootstrapPhase::Ready { managed }));
    Ok(managed)
}

fn install_tool(
    tool: Tool,
    bin_dir: &Path,
    emit: &mut impl FnMut(BootstrapEvent),
) -> Result<(), String> {
    let url = tool
        .download_url()
        .ok_or_else(|| format!("No managed download available for {} on this platform", tool.name()))?;
    let target = bin_dir.join(tool.file_name());
    let temp = bin_dir.join(format!("{}.download", tool.file_name()));

    emit(BootstrapEvent::Log(format!(
        "[deps] Downloading {} from {}",
        tool.name(),
        url
    )));

    let client = reqwest::blocking::Client::builder()
        .user_agent(crate::model::CHROME_UA)
        .connect_timeout(Duration::from_secs(20))
        .timeout(Duration::from_secs(15 * 60))
        .build()
        .map_err(|e| format!("Cannot create download client: {}", e))?;
    let mut resp = client
        .get(&url)
        .send()
        .and_then(|r| r.error_for_status())
        .map_err(|e| format!("Download failed for {}: {}", tool.name(), e))?;

    let total = resp.content_length().unwrap_or(0);
    let mut file = fs::File::create(&temp)
        .map_err(|e| format!("Cannot create '{}': {}", temp.display(), e))?;
    let mut buf = [0u8; 64 * 1024];
    let mut downloaded: u64 = 0;
    let mut last_emit = Instant::now();

    loop {
        let n = resp
            .read(&mut buf)
            .map_err(|e| format!("Download read failed for {}: {}", tool.name(), e))?;
        if n == 0 {
            break;
        }
        file.write_all(&buf[..n])
            .map_err(|e| format!("Cannot write '{}': {}", temp.display(), e))?;
        downloaded += n as u64;

        if last_emit.elapsed() >= Duration::from_millis(200) {
            let progress = if total > 0 {
                (downloaded as f32 / total as f32).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let status = if total > 0 {
                format!(
                    "{:.0}% · {} / {}",
                    progress * 100.0,
                    format_bytes(downloaded),
                    format_bytes(total)
                )
            } else {
                format_bytes(downloaded)
            };
            emit(BootstrapEvent::Phase(BootstrapPhase::Installing {
                tool,
                progress,
                status,
            }));
            last_emit = Instant::now();
        }
    }
    file.flush()
        .map_err(|e| format!("Cannot flush '{}': {}", temp.display(), e))?;
    drop(file);

    emit(BootstrapEvent::Phase(BootstrapPhase::Installing {
        tool,
        progress: 1.0,
        status: "Verifying...".to_string(),
    }));

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&temp, fs::Permissions::from_mode(0o755))
            .map_err(|e| format!("Cannot mark {} executable: {}", tool.name(), e))?;
    }

    if let Err(error) = verify_tool(&temp) {
        let _ = fs::remove_file(&temp);
        return Err(format!("{} failed verification: {}", tool.name(), error));
    }

    if target.exists() {
        let _ = fs::remove_file(&target);
    }
    fs::rename(&temp, &target)
        .map_err(|e| format!("Cannot install {} to '{}': {}", tool.name(), target.display(), e))?;

    emit(BootstrapEvent::Log(format!(
        "[deps] Installed {} -> {}",
        tool.name(),
        target.display()
    )));
    Ok(())
}

fn verify_tool(path: &Path) -> Result<(), String> {
    let output = Command::new(path)
        .arg("--version")
        .output()
        .map_err(|e| e.to_string())?;
    if !output.status.success() {
        return Err(format!("exited with {}", output.status));
    }
    if output.stdout.is_empty() && output.stderr.is_empty() {
        return Err("produced no version output".to_string());
    }
    Ok(())
}

fn format_bytes(bytes: u64) -> String {
    let mb = bytes as f64 / (1024.0 * 1024.0);
    if mb >= 1024.0 {
        format!("{:.2} GB", mb / 1024.0)
    } else {
        format!("{:.1} MB", mb)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = env::temp_dir().join(format!("5kd_deps_{}_{}", name, std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    #[test]
    fn managed_binary_wins_over_path() {
        let managed = temp_dir("managed_wins");
        let path_dir = temp_dir("managed_wins_path");
        let name = Tool::Ffmpeg.file_name();
        fs::write(managed.join(name), b"managed").expect("write managed");
        fs::write(path_dir.join(name), b"path").expect("write path");
        let path_var = env::join_paths([path_dir]).expect("join paths");

        let resolved = resolve_from(Tool::Ffmpeg, Some(&managed), Some(path_var.as_os_str()));

        assert_eq!(resolved, Some(managed.join(name)));
    }

    #[test]
    fn path_is_used_when_managed_is_empty() {
        let managed = temp_dir("empty_managed");
        let path_dir = temp_dir("empty_managed_path");
        let name = Tool::Ffmpeg.file_name();
        fs::write(managed.join(name), b"").expect("write empty managed");
        fs::write(path_dir.join(name), b"system").expect("write path");
        let path_var = env::join_paths([path_dir.clone()]).expect("join paths");

        let resolved = resolve_from(Tool::Ffmpeg, Some(&managed), Some(path_var.as_os_str()));

        assert_eq!(resolved, Some(path_dir.join(name)));
    }

    #[test]
    fn missing_tool_resolves_to_none() {
        let managed = temp_dir("missing");
        let resolved = resolve_from(Tool::Ffprobe, Some(&managed), None);

        assert_eq!(resolved, None);
    }

    #[test]
    fn asset_names_cover_desktop_targets() {
        assert_eq!(
            asset_name(Tool::YtDlp, "windows", "x86_64"),
            Some("yt-dlp.exe")
        );
        assert_eq!(
            asset_name(Tool::Ffmpeg, "macos", "aarch64"),
            Some("ffmpeg-darwin-arm64")
        );
        assert_eq!(
            asset_name(Tool::Ffprobe, "linux", "x86_64"),
            Some("ffprobe-linux-x64")
        );
        assert_eq!(asset_name(Tool::Ffmpeg, "freebsd", "x86_64"), None);
    }

    #[test]
    fn download_urls_are_pinned_per_tool() {
        let url = Tool::Ffmpeg.download_url().unwrap_or_default();
        assert!(url.contains(FFMPEG_RELEASE_TAG));
        assert!(url.ends_with("ffmpeg-win32-x64")
            || url.ends_with("ffmpeg-darwin-arm64")
            || url.ends_with("ffmpeg-darwin-x64")
            || url.ends_with("ffmpeg-linux-x64")
            || url.ends_with("ffmpeg-linux-arm64"));
    }
}
