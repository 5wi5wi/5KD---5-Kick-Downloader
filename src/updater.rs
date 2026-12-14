use serde_json::Value;
use std::env;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::Sender;
use std::thread;
use std::time::{Duration, Instant};

use crate::extract::{non_empty_str, sanitize_filename, shared_http_client};
use crate::model::{
    UiNotifier, UpdateReleaseInfo, WorkerEvent, APP_VERSION, INSTALLER_ASSET_NAME,
};

use crate::integrity::{
    constant_time_eq_hex, is_allowed_github_download_url, is_valid_sha256_hex,
    parse_sha256_manifest, Sha256,
};

fn parse_github_asset_digest(asset: &Value) -> Option<String> {
    let raw = non_empty_str(asset.get("digest"))?;
    let hex = raw
        .strip_prefix("sha256:")
        .or_else(|| raw.strip_prefix("SHA256:"))?;
    if is_valid_sha256_hex(hex) {
        Some(hex.to_ascii_lowercase())
    } else {
        None
    }
}

/// User-private root for downloaded installers (never a world-writable temp dir).
fn updater_root_dir() -> Option<PathBuf> {
    crate::deps::app_data_dir().map(|dir| dir.join("updater"))
}

/// Per-run staging folder so a startup sweep can never delete an in-flight update.
fn updater_staging_dir() -> Option<PathBuf> {
    updater_root_dir().map(|dir| dir.join(format!("updater-{}", std::process::id())))
}

/// Creates `dir` readable only by the current user (0700 on Unix).
fn create_private_dir(dir: &Path) -> Result<(), String> {
    fs::create_dir_all(dir).map_err(|e| format!("Failed to create updater folder: {}", e))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(dir, fs::Permissions::from_mode(0o700))
            .map_err(|e| format!("Failed to restrict updater folder permissions: {}", e))?;
    }
    Ok(())
}

/// Removes staging folders left by earlier runs, never the one this process owns.
/// Returns `true` once nothing stale remains.
fn sweep_leftover_update_files() -> bool {
    let Some(root) = updater_root_dir() else {
        return true;
    };
    let own = updater_staging_dir();
    let Ok(entries) = fs::read_dir(&root) else {
        return true;
    };
    let mut clean = true;
    for entry in entries.flatten() {
        let path = entry.path();
        if Some(&path) == own.as_ref() {
            continue;
        }
        let removed = if path.is_dir() {
            fs::remove_dir_all(&path).is_ok()
        } else {
            fs::remove_file(&path).is_ok()
        };
        if !removed && path.exists() {
            clean = false;
        }
    }
    clean
}

/// Deletes any leftover downloaded installers, staging folders, or updater helper binaries.
pub fn cleanup_leftover_update_files() {
    let _ = sweep_leftover_update_files();
}

/// Retries cleanup briefly in the background so a just-exited Windows update helper
/// has time to release its executable image lock before its folder is removed.
pub fn cleanup_leftover_update_files_async() {
    if sweep_leftover_update_files() {
        return;
    }
    thread::spawn(|| {
        for _ in 0..16 {
            thread::sleep(Duration::from_millis(250));
            if sweep_leftover_update_files() {
                break;
            }
        }
    });
}

/// Splits a tag into its numeric core (`2.0.0`) and its prerelease suffix (`beta.1`).
/// The suffix is never parsed as extra numeric components.
fn split_version_tag(tag: &str) -> (Vec<u32>, Option<&str>) {
    let trimmed = tag
        .trim()
        .trim_start_matches(['v', 'V'])
        .trim_end_matches(['v', 'V']);
    let (core, pre) = match trimmed.find(['-', '+']) {
        Some(idx) => (&trimmed[..idx], Some(&trimmed[idx + 1..])),
        None => (trimmed, None),
    };
    let mut nums = Vec::new();
    for part in core.split(['.', '_']) {
        let digits: String = part.chars().take_while(|c| c.is_ascii_digit()).collect();
        if !digits.is_empty() {
            if let Ok(n) = digits.parse::<u32>() {
                nums.push(n);
            }
        }
    }
    (nums, pre.filter(|p| !p.is_empty()))
}

/// Semver-style prerelease ordering: numeric identifiers compare numerically, others
/// lexically, and a shorter identifier list sorts first.
fn compare_prerelease(a: &str, b: &str) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    let a_parts: Vec<&str> = a.split(['.', '-', '_']).filter(|s| !s.is_empty()).collect();
    let b_parts: Vec<&str> = b.split(['.', '-', '_']).filter(|s| !s.is_empty()).collect();
    for i in 0..a_parts.len().max(b_parts.len()) {
        match (a_parts.get(i), b_parts.get(i)) {
            (Some(x), Some(y)) => {
                let ord = match (x.parse::<u64>(), y.parse::<u64>()) {
                    (Ok(nx), Ok(ny)) => nx.cmp(&ny),
                    _ => x.cmp(y),
                };
                if ord != Ordering::Equal {
                    return ord;
                }
            }
            (Some(_), None) => return Ordering::Greater,
            (None, Some(_)) => return Ordering::Less,
            (None, None) => break,
        }
    }
    Ordering::Equal
}

pub fn parse_version_numbers(tag: &str) -> Vec<u32> {
    split_version_tag(tag).0
}

/// Returns `true` only when both tags contain numeric version components and `latest` > `current`.
/// Prerelease tags (`2.0.0-beta.1`) sort older than the matching stable release (`2.0.0`).
/// Non-numeric tags (e.g., `"stable"`) never trigger an update.
pub fn is_newer_version(latest: &str, current: &str) -> bool {
    let (a, a_pre) = split_version_tag(latest);
    let (b, b_pre) = split_version_tag(current);
    if a.is_empty() || b.is_empty() {
        return false;
    }
    let len = a.len().max(b.len());
    for i in 0..len {
        let av = *a.get(i).unwrap_or(&0);
        let bv = *b.get(i).unwrap_or(&0);
        if av != bv {
            return av > bv;
        }
    }
    match (a_pre, b_pre) {
        (None, None) => false,
        (None, Some(_)) => true,
        (Some(_), None) => false,
        (Some(x), Some(y)) => compare_prerelease(x, y) == std::cmp::Ordering::Greater,
    }
}

pub fn format_bytes(bytes: u64) -> String {
    if bytes >= 1_073_741_824 {
        format!("{:.2} GB", bytes as f64 / 1_073_741_824.0)
    } else if bytes >= 1_048_576 {
        format!("{:.1} MB", bytes as f64 / 1_048_576.0)
    } else if bytes >= 1024 {
        format!("{:.0} KB", bytes as f64 / 1024.0)
    } else {
        format!("{} B", bytes)
    }
}

/// HTTP client that only follows redirects to GitHub-controlled download hosts.
fn github_download_client(
    connect_timeout: Duration,
    timeout: Duration,
) -> Result<reqwest::blocking::Client, String> {
    let redirect_policy = reqwest::redirect::Policy::custom(|attempt| {
        if attempt.previous().len() >= 10 {
            attempt.error("Too many redirects while downloading update")
        } else if !is_allowed_github_download_url(attempt.url().as_str()) {
            attempt.error("Refused redirect to untrusted host during update download")
        } else {
            attempt.follow()
        }
    });

    reqwest::blocking::Client::builder()
        .user_agent(format!("5KD-Updater/{}", APP_VERSION))
        .connect_timeout(connect_timeout)
        .timeout(timeout)
        .redirect(redirect_policy)
        .build()
        .map_err(|e| format!("Failed to initialize download client: {}", e))
}

fn fetch_manifest_sha256(
    ua: &str,
    assets: &[Value],
    asset_name: &str,
) -> Result<Option<String>, String> {
    let per_asset_sha = format!("{}.sha256", asset_name);
    let manifest_asset = assets.iter().find(|a| {
        non_empty_str(a.get("name"))
            .map(|n| {
                n.eq_ignore_ascii_case("SHA256SUMS.txt")
                    || n.eq_ignore_ascii_case("SHA256SUMS")
                    || n.eq_ignore_ascii_case(&per_asset_sha)
            })
            .unwrap_or(false)
    });

    let Some(manifest) = manifest_asset else {
        return Ok(None);
    };

    let manifest_url = non_empty_str(manifest.get("browser_download_url"))
        .ok_or_else(|| "Checksum manifest asset is missing download URL".to_string())?;
    if !is_allowed_github_download_url(manifest_url) {
        return Err("Refused untrusted checksum manifest URL".to_string());
    }

    let resp = github_download_client(Duration::from_secs(15), Duration::from_secs(60))?
        .get(manifest_url)
        .header("User-Agent", ua)
        .send()
        .map_err(|e| format!("Failed downloading SHA256SUMS manifest: {}", e))?;
    if !resp.status().is_success() {
        return Err(format!(
            "Failed downloading SHA256SUMS manifest: HTTP {}",
            resp.status().as_u16()
        ));
    }
    let text = resp
        .text()
        .map_err(|e| format!("Failed reading SHA256SUMS manifest: {}", e))?;
    Ok(parse_sha256_manifest(&text, asset_name))
}

/// Strict `owner/repo` slug: letters, digits, `.`, `_`, `-`, exactly one slash.
fn is_valid_repo_slug(repo: &str) -> bool {
    let Some((owner, name)) = repo.split_once('/') else {
        return false;
    };
    let slug_ok = |part: &str| {
        !part.is_empty()
            && part != "."
            && part != ".."
            && part
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
    };
    slug_ok(owner) && slug_ok(name)
}

pub fn check_github_latest_release(repo: &str) -> Result<Option<UpdateReleaseInfo>, String> {
    let clean_repo = repo.trim().trim_matches('/');
    if clean_repo.is_empty() {
        return Err(
            "GitHub repository is not configured (set owner/repo in build or About tab)."
                .to_string(),
        );
    }
    if !is_valid_repo_slug(clean_repo) {
        return Err(format!(
            "Invalid GitHub repository '{}': expected owner/repo using only letters, digits, '.', '_', '-'.",
            clean_repo
        ));
    }

    let client = shared_http_client()?;
    let latest_url = format!("https://api.github.com/repos/{}/releases/latest", clean_repo);
    let ua = format!("5KD-Updater/{}", APP_VERSION);

    let resp = client
        .get(&latest_url)
        .header("Accept", "application/vnd.github+json")
        .header("User-Agent", &ua)
        .send()
        .map_err(|e| format!("Network error checking GitHub: {}", e))?;

    let release_val: Value = if resp.status().is_success() {
        resp.json()
            .map_err(|e| format!("Invalid GitHub release JSON: {}", e))?
    } else if resp.status().as_u16() == 404 {
        // Fallback if latest release is prerelease or tag-only list
        let list_url = format!(
            "https://api.github.com/repos/{}/releases?per_page=1",
            clean_repo
        );
        let list_resp = client
            .get(&list_url)
            .header("Accept", "application/vnd.github+json")
            .header("User-Agent", &ua)
            .send()
            .map_err(|e| format!("Network error checking GitHub releases: {}", e))?;
        if !list_resp.status().is_success() {
            return Err(format!("GitHub API returned HTTP {}", list_resp.status().as_u16()));
        }
        let arr: Value = list_resp
            .json()
            .map_err(|e| format!("Invalid GitHub releases list JSON: {}", e))?;
        arr.as_array()
            .and_then(|items| items.first())
            .cloned()
            .ok_or_else(|| "No GitHub releases found for this repository".to_string())?
    } else {
        return Err(format!("GitHub API returned HTTP {}", resp.status().as_u16()));
    };

    let tag_name = non_empty_str(release_val.get("tag_name"))
        .ok_or_else(|| "GitHub release missing tag_name".to_string())?
        .to_string();

    if !is_newer_version(&tag_name, APP_VERSION) {
        return Ok(None);
    }

    let assets = release_val
        .get("assets")
        .and_then(|a| a.as_array())
        .ok_or_else(|| format!("Release {} has no downloadable assets", tag_name))?;

    // Match the exact same installer/package used for this platform
    let matched_asset = assets
        .iter()
        .find(|a| {
            non_empty_str(a.get("name"))
                .map(|n| n.eq_ignore_ascii_case(INSTALLER_ASSET_NAME))
                .unwrap_or(false)
        })
        .ok_or_else(|| {
            format!(
                "Release {} does not contain matching installer '{}'",
                tag_name, INSTALLER_ASSET_NAME
            )
        })?;

    let asset_name = non_empty_str(matched_asset.get("name"))
        .unwrap_or(INSTALLER_ASSET_NAME)
        .to_string();
    let download_url = non_empty_str(matched_asset.get("browser_download_url"))
        .ok_or_else(|| "Release asset missing download URL".to_string())?
        .to_string();
    if !is_allowed_github_download_url(&download_url) {
        return Err("Refused untrusted update download URL".to_string());
    }

    // Require a published SHA-256 digest (from SHA256SUMS.txt and/or GitHub asset digest)
    let api_digest = parse_github_asset_digest(matched_asset);
    let manifest_digest = fetch_manifest_sha256(&ua, assets, &asset_name)?;
    let expected_sha256 = match (manifest_digest, api_digest) {
        (Some(m), Some(a)) => {
            if !constant_time_eq_hex(&m, &a) {
                return Err(format!(
                    "Release {} checksum mismatch between SHA256SUMS.txt and GitHub asset digest; refusing update.",
                    tag_name
                ));
            }
            m
        }
        (Some(m), None) => m,
        (None, Some(a)) => a,
        (None, None) => {
            return Err(format!(
                "Release {} is missing a SHA-256 checksum for '{}' (no SHA256SUMS.txt or asset digest); refusing unverified update.",
                tag_name, asset_name
            ));
        }
    };

    let asset_size = matched_asset
        .get("size")
        .and_then(|s| s.as_u64())
        .unwrap_or(0);
    let release_notes = non_empty_str(release_val.get("body"))
        .unwrap_or("")
        .lines()
        .take(6)
        .collect::<Vec<_>>()
        .join("\n");

    Ok(Some(UpdateReleaseInfo {
        tag_name,
        asset_name,
        download_url,
        expected_sha256,
        asset_size,
        release_notes,
    }))
}

#[cfg(target_os = "windows")]
const UPDATE_HELPER_FLAG: &str = "--5kd-apply-update";

#[cfg(target_os = "windows")]
fn strip_windows_verbatim_prefix(path: &Path) -> PathBuf {
    let s = path.to_string_lossy();
    if let Some(stripped) = s.strip_prefix(r"\\?\") {
        if !stripped.starts_with("UNC\\") {
            return PathBuf::from(stripped);
        }
    }
    path.to_path_buf()
}

#[cfg(target_os = "windows")]
fn wait_for_windows_pid_exit(pid: u32, timeout_ms: u32) {
    use std::ffi::c_void;

    const SYNCHRONIZE: u32 = 0x0010_0000;

    #[link(name = "kernel32")]
    extern "system" {
        fn OpenProcess(
            dw_desired_access: u32,
            b_inherit_handle: i32,
            dw_process_id: u32,
        ) -> *mut c_void;
        fn WaitForSingleObject(h_handle: *mut c_void, dw_milliseconds: u32) -> u32;
        fn CloseHandle(h_object: *mut c_void) -> i32;
    }

    // SAFETY: Standard Win32 synchronization calls on a process handle checked for null
    // before use and always closed before returning.
    unsafe {
        let handle = OpenProcess(SYNCHRONIZE, 0, pid);
        if !handle.is_null() {
            let _ = WaitForSingleObject(handle, timeout_ms);
            let _ = CloseHandle(handle);
        }
    }
}

/// Runs headless when this GUI-subsystem binary is re-invoked from the temp folder
/// as the Windows update helper. Avoids spawning cmd.exe/tasklist/findstr entirely,
/// preventing any console or Windows Terminal window from appearing or hanging.
#[cfg(target_os = "windows")]
pub fn maybe_run_windows_update_helper() -> bool {
    use std::ffi::OsString;

    let mut args = env::args_os();
    let _self_bin = args.next();
    let Some(first) = args.next() else {
        return false;
    };
    if first.to_str() != Some(UPDATE_HELPER_FLAG) {
        return false;
    }

    let mut parent_pid: Option<u32> = None;
    let mut installer_path: Option<PathBuf> = None;
    let mut install_dir: Option<PathBuf> = None;
    let mut exe_path: Option<PathBuf> = None;

    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--pid") => {
                if let Some(val) = args.next() {
                    parent_pid = val.to_string_lossy().parse::<u32>().ok();
                }
            }
            Some("--installer") => {
                if let Some(val) = args.next() {
                    installer_path = Some(PathBuf::from(val));
                }
            }
            Some("--install-dir") => {
                if let Some(val) = args.next() {
                    install_dir = Some(PathBuf::from(val));
                }
            }
            Some("--exe") => {
                if let Some(val) = args.next() {
                    exe_path = Some(PathBuf::from(val));
                }
            }
            _ => {}
        }
    }

    // 1. Wait cleanly for the parent 5KD.exe process to exit
    if let Some(pid) = parent_pid {
        wait_for_windows_pid_exit(pid, 20_000);
    }
    // Brief grace period so Windows finishes releasing the executable image lock
    thread::sleep(Duration::from_millis(350));

    // 2. Run the downloaded Inno Setup installer silently and wait for completion
    if let Some(ref installer) = installer_path {
        let mut cmd = Command::new(installer);
        cmd.args([
            "/VERYSILENT",
            "/SUPPRESSMSGBOXES",
            "/NORESTART",
            "/CLOSEAPPLICATIONS",
            "/FORCECLOSEAPPLICATIONS",
        ]);
        if let Some(ref dir) = install_dir {
            let mut dir_arg = OsString::from("/DIR=");
            dir_arg.push(dir.as_os_str());
            cmd.arg(dir_arg);
        }
        cmd.current_dir(env::temp_dir())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());

        let installer_ok = matches!(cmd.status(), Ok(status) if status.success());

        // Only delete the setup executable once it actually installed; a failed run keeps
        // the installer on disk for diagnostics instead of vanishing silently.
        if installer_ok {
            for _ in 0..10 {
                if !installer.exists() || fs::remove_file(installer).is_ok() {
                    break;
                }
                thread::sleep(Duration::from_millis(200));
            }
        }
    }

    // 3. Relaunch the updated 5KD.exe (retries briefly while filesystem/AV finalizes)
    let fallback_exe = install_dir.as_ref().map(|d| d.join("5KD.exe"));
    for _ in 0..16 {
        let candidate = exe_path
            .as_deref()
            .filter(|p| p.exists())
            .or_else(|| fallback_exe.as_deref().filter(|p| p.exists()));
        if let Some(target) = candidate {
            let mut launch = Command::new(target);
            if let Some(parent) = target.parent() {
                launch.current_dir(parent);
            }
            if launch
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .is_ok()
            {
                break;
            }
        }
        thread::sleep(Duration::from_millis(250));
    }

    true
}

#[cfg(target_os = "windows")]
fn spawn_platform_installer_and_restart(
    installer_path: &Path,
    updater_dir: &Path,
) -> Result<(), String> {
    let current_exe =
        env::current_exe().map_err(|e| format!("Could not resolve current executable: {}", e))?;
    let current_exe_clean = strip_windows_verbatim_prefix(&current_exe);
    let install_dir = current_exe_clean
        .parent()
        .ok_or_else(|| "Could not resolve installation directory".to_string())?;

    let install_dir_clean = {
        let s = install_dir.to_string_lossy();
        if s.len() > 3 {
            PathBuf::from(s.trim_end_matches('\\'))
        } else {
            install_dir.to_path_buf()
        }
    };

    // Copy this GUI-subsystem executable into the temp updater folder so it can run
    // completely invisibly without locking the installed 5KD.exe or spawning cmd.exe.
    let helper_exe = updater_dir.join("5KD-updater-helper.exe");
    fs::copy(&current_exe_clean, &helper_exe)
        .map_err(|e| format!("Failed to prepare Windows update helper: {}", e))?;

    let pid_str = std::process::id().to_string();

    Command::new(&helper_exe)
        .arg(UPDATE_HELPER_FLAG)
        .arg("--pid")
        .arg(&pid_str)
        .arg("--installer")
        .arg(installer_path)
        .arg("--install-dir")
        .arg(&install_dir_clean)
        .arg("--exe")
        .arg(&current_exe_clean)
        .current_dir(env::temp_dir())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("Failed to launch update helper: {}", e))?;

    Ok(())
}

#[cfg(not(target_os = "windows"))]
fn shell_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

/// Probes the install folder so we fail before the app exits and cannot be replaced.
#[cfg(not(target_os = "windows"))]
fn ensure_dir_writable(dir: &Path) -> Result<(), String> {
    let probe = dir.join(".5kd-write-probe");
    match fs::write(&probe, b"") {
        Ok(()) => {
            let _ = fs::remove_file(&probe);
            Ok(())
        }
        Err(e) => Err(format!(
            "Installation folder '{}' is not writable ({}); run the updater with the permissions that installed 5KD.",
            dir.display(),
            e
        )),
    }
}

#[cfg(not(target_os = "windows"))]
fn spawn_platform_installer_and_restart(
    archive_path: &Path,
    updater_dir: &Path,
) -> Result<(), String> {
    let current_exe =
        env::current_exe().map_err(|e| format!("Could not resolve current executable: {}", e))?;
    let install_dir = current_exe
        .parent()
        .ok_or_else(|| "Could not resolve installation directory".to_string())?;
    ensure_dir_writable(install_dir)?;

    let extract_dir = updater_dir.join("extract");
    fs::create_dir_all(&extract_dir)
        .map_err(|e| format!("Failed to create extract directory: {}", e))?;

    let status = Command::new("tar")
        .args([
            "-xzf",
            &archive_path.display().to_string(),
            "-C",
            &extract_dir.display().to_string(),
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map_err(|e| format!("Failed to extract update archive: {}", e))?;

    if !status.success() {
        return Err("Failed to extract downloaded update archive".to_string());
    }

    // Locate extracted 5KD binary
    let mut extracted_bin: Option<PathBuf> = None;
    if let Ok(entries) = fs::read_dir(&extract_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_file() {
                if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
                    if name.starts_with("5KD") {
                        extracted_bin = Some(path);
                        break;
                    }
                }
            }
        }
    }
    let new_bin = extracted_bin
        .ok_or_else(|| "Extracted update archive did not contain the 5KD binary".to_string())?;

    let script_path = updater_dir.join("apply_update.sh");
    let pid = std::process::id();
    let exe_q = shell_quote(&current_exe.display().to_string());
    let new_bin_q = shell_quote(&new_bin.display().to_string());
    let updater_dir_q = shell_quote(&updater_dir.display().to_string());

    let script_content = format!(
        "#!/bin/sh\n\
         PID={pid}\n\
         i=0\n\
         while kill -0 \"$PID\" 2>/dev/null && [ \"$i\" -lt 15 ]; do\n\
           sleep 1\n\
           i=$((i + 1))\n\
         done\n\
         cp -f {new_bin} {exe}.new && chmod +x {exe}.new && mv -f {exe}.new {exe}\n\
         rm -rf {updater_dir}\n\
         nohup {exe} >/dev/null 2>&1 &\n",
        pid = pid,
        new_bin = new_bin_q,
        exe = exe_q,
        updater_dir = updater_dir_q,
    );

    fs::write(&script_path, script_content)
        .map_err(|e| format!("Failed to write Unix update script: {}", e))?;

    Command::new("sh")
        .arg(&script_path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("Failed to launch update helper: {}", e))?;

    Ok(())
}

/// Streams the matching GitHub installer directly inside the app, verifies its SHA-256
/// digest against the release checksum before execution, runs it silently, and restarts.
pub fn download_and_install_update(
    info: &UpdateReleaseInfo,
    tx: &Sender<WorkerEvent>,
    notifier: &UiNotifier,
) -> Result<(), String> {
    if !is_allowed_github_download_url(&info.download_url) {
        return Err("Refused untrusted download URL".to_string());
    }
    if !is_valid_sha256_hex(&info.expected_sha256) {
        return Err("Refused update with missing or malformed SHA-256 checksum".to_string());
    }

    let updater_dir = updater_staging_dir()
        .ok_or_else(|| "Failed to resolve a private app data folder for updates".to_string())?;
    create_private_dir(&updater_dir)?;

    let safe_asset = sanitize_filename(&info.asset_name, INSTALLER_ASSET_NAME);
    let part_path = updater_dir.join(format!("{}.part", safe_asset));
    let final_path = updater_dir.join(&safe_asset);

    let dl_client = github_download_client(Duration::from_secs(15), Duration::from_secs(300))?;

    let mut resp = dl_client
        .get(&info.download_url)
        .header("Accept", "application/octet-stream")
        .send()
        .map_err(|e| format!("Failed to download update: {}", e))?;

    if !resp.status().is_success() {
        return Err(format!(
            "Update download failed with HTTP {}",
            resp.status().as_u16()
        ));
    }

    let total_bytes = resp.content_length().unwrap_or(info.asset_size);
    let mut out_file = fs::File::create(&part_path)
        .map_err(|e| format!("Failed to create temporary installer file: {}", e))?;

    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    let mut downloaded: u64 = 0;
    let mut last_emit = Instant::now()
        .checked_sub(Duration::from_secs(1))
        .unwrap_or_else(Instant::now);

    loop {
        let n = resp
            .read(&mut buf)
            .map_err(|e| format!("Interrupted while downloading update: {}", e))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        out_file
            .write_all(&buf[..n])
            .map_err(|e| format!("Failed writing update file: {}", e))?;
        downloaded += n as u64;

        if last_emit.elapsed() >= Duration::from_millis(80)
            || (total_bytes > 0 && downloaded >= total_bytes)
        {
            last_emit = Instant::now();
            let _ = tx.send(WorkerEvent::UpdateProgress {
                tag_name: info.tag_name.clone(),
                asset_name: info.asset_name.clone(),
                downloaded,
                total: total_bytes,
            });
            notifier.wake_throttled();
        }
    }

    out_file
        .flush()
        .map_err(|e| format!("Failed flushing installer file: {}", e))?;
    drop(out_file);

    let actual_sha256 = hasher.finalize_hex();
    if !constant_time_eq_hex(&actual_sha256, &info.expected_sha256) {
        let _ = fs::remove_file(&part_path);
        return Err(format!(
            "Update integrity check failed (SHA-256 mismatch): expected {}, got {}. Refused to execute.",
            info.expected_sha256.to_ascii_lowercase(),
            actual_sha256
        ));
    }

    fs::rename(&part_path, &final_path)
        .map_err(|e| format!("Failed finalizing installer file: {}", e))?;

    let _ = tx.send(WorkerEvent::Log(format!(
        "[updater] Verified SHA-256 ({}...) for {} ({}), installing silently and restarting...",
        &actual_sha256[..12],
        info.asset_name,
        format_bytes(downloaded)
    )));
    notifier.wake_immediate();

    spawn_platform_installer_and_restart(&final_path, &updater_dir)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_version_numbers_handles_common_tag_formats() {
        assert_eq!(parse_version_numbers("v1.2.3"), vec![1, 2, 3]);
        assert_eq!(parse_version_numbers("1.0v"), vec![1, 0]);
        assert_eq!(parse_version_numbers("V2.10.4-rc1"), vec![2, 10, 4]);
        assert_eq!(parse_version_numbers("stable"), Vec::<u32>::new());
        assert_eq!(parse_version_numbers(""), Vec::<u32>::new());
    }

    #[test]
    fn is_newer_version_compares_numerics_and_rejects_unparseable_tags() {
        assert!(is_newer_version("v1.2.0", "1.1.9"));
        assert!(is_newer_version("1.0.1", "1.0v"));
        assert!(is_newer_version("v2.0", "v1.9.9"));
        assert!(!is_newer_version("1.0.0", "1.0v"));
        assert!(!is_newer_version("v1.0.0", "v1.0.1"));

        // Non-numeric tags must never trigger an update
        assert!(!is_newer_version("stable", "1.0.0"));
        assert!(!is_newer_version("latest", "1.0v"));
        assert!(!is_newer_version("1.2.0", "nightly"));
        assert!(!is_newer_version("", "1.0.0"));
    }

    #[test]
    fn prerelease_tags_sort_older_than_matching_stable_release() {
        assert!(!is_newer_version("v2.0.0-beta.1", "v2.0.0"));
        assert!(!is_newer_version("2.0.0-rc1", "2.0.0"));
        assert!(is_newer_version("v2.0.0", "v2.0.0-beta.1"));
        assert!(is_newer_version("v2.0.0", "2.0.0-rc1"));

        // Prerelease suffix is not a fourth numeric component
        assert_eq!(parse_version_numbers("v2.0.0-beta.1"), vec![2, 0, 0]);
        assert_eq!(parse_version_numbers("2.0.0-rc1"), vec![2, 0, 0]);

        // Prerelease vs prerelease, and a higher core still wins
        assert!(is_newer_version("v2.0.0-rc.2", "v2.0.0-rc.1"));
        assert!(!is_newer_version("v2.0.0-beta.9", "v2.0.0-beta.10"));
        assert!(is_newer_version("v2.0.0-beta.10", "v2.0.0-beta.9"));
        assert!(!is_newer_version("v2.0.0-beta.1", "v2.0.0-beta.1"));
        assert!(is_newer_version("v2.1.0-beta.1", "v2.0.0"));
    }

    #[test]
    fn trailing_v_suffix_is_ignored() {
        assert!(is_newer_version("2.3v", "2.2"));
        assert!(!is_newer_version("2.2v", "2.3"));
        assert_eq!(parse_version_numbers("2.3v"), vec![2, 3]);
    }

    #[test]
    fn repo_slug_validation_rejects_malformed_values() {
        assert!(is_valid_repo_slug("5wi/5KD"));
        assert!(is_valid_repo_slug("owner.name/repo_name-1"));
        for bad in [
            "",
            "owner",
            "owner/",
            "/repo",
            "owner/repo/extra",
            "own er/repo",
            "owner/re po",
            "owner/repo?x=1",
            "owner\\repo",
            "../etc",
            "./repo",
        ] {
            assert!(!is_valid_repo_slug(bad), "should reject {:?}", bad);
        }
        assert!(check_github_latest_release("../etc").is_err());
        assert!(check_github_latest_release("owner/repo/extra").is_err());
    }

    #[test]
    fn sha256_matches_nist_fips_180_4_test_vectors() {
        // Empty string
        assert_eq!(
            Sha256::new().finalize_hex(),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );

        // "abc"
        let mut h = Sha256::new();
        h.update(b"abc");
        assert_eq!(
            h.finalize_hex(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );

        // Multi-block streaming vector
        let mut h2 = Sha256::new();
        let msg = b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq";
        h2.update(&msg[..17]);
        h2.update(&msg[17..]);
        assert_eq!(
            h2.finalize_hex(),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
    }

    #[test]
    fn parse_sha256_manifest_matches_asset_names() {
        let manifest = "\
            # Release checksums\n\
            ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad  5KD-windows-x86_64-setup.exe\n\
            e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855 *./5KD-linux-x86_64.tar.gz\n";

        assert_eq!(
            parse_sha256_manifest(manifest, "5KD-windows-x86_64-setup.exe").as_deref(),
            Some("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad")
        );
        assert_eq!(
            parse_sha256_manifest(manifest, "5KD-linux-x86_64.tar.gz").as_deref(),
            Some("e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855")
        );
        assert_eq!(
            parse_sha256_manifest(manifest, "5KD-macos-arm64.tar.gz"),
            None
        );
    }
}
