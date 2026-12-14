use std::env;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::config::config_file_path;
use crate::integrity::{
    constant_time_eq_hex, is_allowed_github_api_url, is_allowed_github_download_url,
    is_valid_sha256_hex, parse_sha256_manifest, sha256_file,
};

const FFMPEG_RELEASE_TAG: &str = "b6.1.1";
const FFMPEG_STATIC_REPO: &str = "eugeneware/ffmpeg-static";
const YTDLP_CHECKSUM_URL: &str =
    "https://github.com/yt-dlp/yt-dlp/releases/latest/download/SHA2-256SUMS";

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

    /// Version flag the tool actually accepts; `ffmpeg`/`ffprobe` reject `--version`.
    pub fn version_arg(self) -> &'static str {
        match self {
            Tool::YtDlp => "--version",
            Tool::Ffmpeg | Tool::Ffprobe => "-version",
        }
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

/// Verified SHA-256 digests from `eugeneware/ffmpeg-static` release `b6.1.1`.
/// Pinned so installs never depend on the rate-limited GitHub API.
fn pinned_ffmpeg_sha256(asset: &str) -> Option<&'static str> {
    Some(match asset {
        "ffmpeg-win32-x64" => "04e1307997530f9cf2fe35cba2ca7e8875ca91da02f89d6c7243df819c94ad00",
        "ffmpeg-darwin-arm64" => "a90e3db6a3fd35f6074b013f948b1aa45b31c6375489d39e572bea3f18336584",
        "ffmpeg-darwin-x64" => "ebdddc936f61e14049a2d4b549a412b8a40deeff6540e58a9f2a2da9e6b18894",
        "ffmpeg-linux-arm64" => "6bb182d0d75d23028db82e9e4f723ca69b853d055698486e6984ddb2c06fb8ce",
        "ffmpeg-linux-x64" => "e7e7fb30477f717e6f55f9180a70386c62677ef8a4d4d1a5d948f4098aa3eb99",
        "ffprobe-win32-x64" => "3a7e2dc003dc2cd1472827e4c7c4f056ae1ae0ae7c5bbc580c99b49827351ba4",
        "ffprobe-darwin-arm64" => {
            "bb2db6f5d8cef919da12fbf592119a987202a8c060a886f3cab091f9cab90b64"
        }
        "ffprobe-darwin-x64" => {
            "fa3add0ce901f7241abe0dfc0155d958fc834aca3f8ce61f87cc712ae669c1e0"
        }
        "ffprobe-linux-arm64" => {
            "d17ae9b4c297d48e2521ba14e417bb0537c6ff77c584cdbcd6bb0d8d0307a2e8"
        }
        "ffprobe-linux-x64" => {
            "4f231a1960d83e403d08f7971e271707bec278a9ae18e21b8b5b03186668450d"
        }
        _ => return None,
    })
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
    if !is_allowed_github_download_url(&url) {
        return Err(format!("Refused untrusted download URL for {}", tool.name()));
    }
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
    let expected_sha256 = fetch_expected_sha256(&client, tool)?;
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
        status: "Verifying checksum...".to_string(),
    }));
    verify_downloaded_sha256(&temp, &expected_sha256)
        .map_err(|e| format!("{} failed checksum verification: {}", tool.name(), e))?;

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

    if let Err(error) = verify_tool(tool, &temp) {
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

fn verify_tool(tool: Tool, path: &Path) -> Result<(), String> {
    let mut command = Command::new(path);
    command.arg(tool.version_arg());
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(crate::process::CREATE_NO_WINDOW);
    }
    let output = command.output().map_err(|e| e.to_string())?;
    if !output.status.success() {
        return Err(format!("exited with {}", output.status));
    }
    if output.stdout.is_empty() && output.stderr.is_empty() {
        return Err("produced no version output".to_string());
    }
    Ok(())
}

/// Fetches the expected SHA-256 for the tool's release asset from its pinned source.
fn fetch_expected_sha256(
    client: &reqwest::blocking::Client,
    tool: Tool,
) -> Result<String, String> {
    let asset = asset_name(tool, env::consts::OS, env::consts::ARCH)
        .ok_or_else(|| format!("No checksum source for {} on this platform", tool.name()))?;

    match tool {
        Tool::YtDlp => {
            if !is_allowed_github_download_url(YTDLP_CHECKSUM_URL) {
                return Err("Refused untrusted yt-dlp checksum URL".to_string());
            }
            let text = client
                .get(YTDLP_CHECKSUM_URL)
                .send()
                .and_then(|r| r.error_for_status())
                .and_then(|r| r.text())
                .map_err(|e| format!("Cannot download yt-dlp SHA2-256SUMS: {}", e))?;
            parse_sha256_manifest(&text, asset)
                .ok_or_else(|| format!("SHA2-256SUMS has no entry for {}", asset))
        }
        Tool::Ffmpeg | Tool::Ffprobe => {
            if let Some(pinned) = pinned_ffmpeg_sha256(asset) {
                return Ok(pinned.to_string());
            }
            let api_url = format!(
                "https://api.github.com/repos/{}/releases/tags/{}",
                FFMPEG_STATIC_REPO, FFMPEG_RELEASE_TAG
            );
            if !is_allowed_github_api_url(&api_url) {
                return Err("Refused untrusted ffmpeg checksum URL".to_string());
            }
            let release: Value = client
                .get(&api_url)
                .header("Accept", "application/vnd.github+json")
                .send()
                .and_then(|r| r.error_for_status())
                .and_then(|r| r.json())
                .map_err(|e| format!("Cannot download ffmpeg release checksums: {}", e))?;
            release
                .get("assets")
                .and_then(Value::as_array)
                .and_then(|assets| {
                    assets
                        .iter()
                        .find(|a| a.get("name").and_then(Value::as_str) == Some(asset))
                })
                .and_then(|a| a.get("digest"))
                .and_then(Value::as_str)
                .and_then(|digest| {
                    digest
                        .strip_prefix("sha256:")
                        .or_else(|| digest.strip_prefix("SHA256:"))
                })
                .filter(|hex| is_valid_sha256_hex(hex))
                .map(str::to_ascii_lowercase)
                .ok_or_else(|| format!("Release checksum missing for {}", asset))
        }
    }
}

/// Rejects a downloaded artifact whose digest differs from the release manifest, deleting it.
fn verify_downloaded_sha256(path: &Path, expected: &str) -> Result<(), String> {
    let actual =
        sha256_file(path).map_err(|e| format!("Cannot hash '{}': {}", path.display(), e))?;
    if !constant_time_eq_hex(&actual, expected) {
        let _ = fs::remove_file(path);
        return Err(format!(
            "SHA-256 mismatch (expected {}, got {})",
            expected.to_ascii_lowercase(),
            actual
        ));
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

    #[test]
    fn version_arg_matches_each_tool_cli() {
        assert_eq!(Tool::YtDlp.version_arg(), "--version");
        assert_eq!(Tool::Ffmpeg.version_arg(), "-version");
        assert_eq!(Tool::Ffprobe.version_arg(), "-version");
    }

    #[test]
    fn downloaded_sha256_mismatch_is_rejected_and_deleted() {
        let dir = temp_dir("sha_mismatch");
        let file = dir.join("yt-dlp.exe.download");
        fs::write(&file, b"tampered payload").expect("write payload");
        let wrong = "0".repeat(64);

        let error = verify_downloaded_sha256(&file, &wrong).expect_err("must reject mismatch");

        assert!(error.contains("SHA-256 mismatch"), "unexpected error: {error}");
        assert!(!file.exists(), "mismatched download must be deleted");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn downloaded_sha256_match_is_accepted() {
        let dir = temp_dir("sha_match");
        let file = dir.join("yt-dlp.exe.download");
        fs::write(&file, b"clean payload").expect("write payload");
        let expected = sha256_file(&file).expect("hash payload");

        verify_downloaded_sha256(&file, &expected).expect("matching digest accepted");

        assert!(file.exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn pinned_ffmpeg_digests_cover_every_desktop_asset() {
        let targets = [
            ("windows", "x86_64"),
            ("macos", "aarch64"),
            ("macos", "x86_64"),
            ("linux", "aarch64"),
            ("linux", "x86_64"),
        ];

        for tool in [Tool::Ffmpeg, Tool::Ffprobe] {
            for (os, arch) in targets {
                let asset = asset_name(tool, os, arch).expect("desktop asset");
                let digest = pinned_ffmpeg_sha256(asset)
                    .unwrap_or_else(|| panic!("missing pinned digest for {asset}"));
                assert!(is_valid_sha256_hex(digest), "invalid digest for {asset}");
                assert_eq!(digest, digest.to_ascii_lowercase());
            }
        }

        assert_eq!(pinned_ffmpeg_sha256("ffmpeg-freebsd-x64"), None);
    }
}
