#[cfg(not(target_os = "android"))]
use eframe::egui;
use std::io::{BufReader, Read};
#[cfg(not(target_os = "android"))]
use std::io::Cursor;
#[cfg(target_os = "windows")]
use std::os::windows::process::CommandExt;
#[cfg(not(target_os = "android"))]
use std::process::Stdio;
#[cfg(not(target_os = "android"))]
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
#[cfg(not(target_os = "android"))]
use std::sync::{Arc, Mutex};

use crate::config::Resolution;
use crate::deps::{self, Tool};
#[cfg(not(target_os = "android"))]
use crate::extract::shared_http_client;
use crate::hls::probe_hls_stream;
#[cfg(not(target_os = "android"))]
use crate::model::{ExtractedVodMeta, HlsSegmentEntry, WorkerEvent, CHROME_UA};
#[cfg(target_os = "android")]
use crate::model::{ExtractedVodMeta, WorkerEvent};
#[cfg(target_os = "windows")]
use crate::process::CREATE_NO_WINDOW;

#[derive(Clone, Copy, Default)]
pub struct StreamProbeInfo {
    pub duration_secs: Option<f64>,
    pub fps: Option<f64>,
    pub total_frames: Option<u64>,
    pub exact_frame_count: bool,
}

#[derive(Clone, Copy)]
pub struct ProgressTarget {
    pub duration_secs: Option<f64>,
    pub fps: Option<f64>,
    pub total_frames: Option<u64>,
    pub exact_frame_count: bool,
    pub start_secs: Option<f64>,
    pub end_secs: Option<f64>,
    pub audio_only: bool,
}

impl ProgressTarget {
    pub fn update_from_stream_duration(&mut self, full_secs: f64) {
        if !full_secs.is_finite() || full_secs <= 0.0 {
            return;
        }
        let target = match (self.start_secs, self.end_secs) {
            (Some(s), Some(e)) if e.min(full_secs) > s => Some(e.min(full_secs) - s),
            (None, Some(e)) if e > 0.0 => Some(e.min(full_secs)),
            (Some(s), None) if full_secs > s => Some(full_secs - s),
            (None, None) => Some(full_secs),
            _ => Some(full_secs),
        };
        if let Some(d) = target.filter(|&v| v > 0.0) {
            self.duration_secs = Some(d);
            if !self.audio_only && !self.exact_frame_count {
                if let Some(fps) = self.fps.filter(|&f| f > 0.0) {
                    self.total_frames = Some((d * fps).round() as u64);
                }
            }
        }
    }

    pub fn update_fps(&mut self, fps: f64) {
        if !fps.is_finite() || fps <= 0.0 || fps > 240.0 || self.audio_only {
            return;
        }
        self.fps = Some(fps);
        if !self.exact_frame_count {
            if let Some(d) = self.duration_secs.filter(|&v| v > 0.0) {
                self.total_frames = Some((d * fps).round() as u64);
            }
        }
    }
}

pub fn parse_hms_to_secs(raw: &str) -> Option<f64> {
    let s = raw.trim();
    if s.is_empty() || s.eq_ignore_ascii_case("N/A") || s.starts_with('-') {
        return None;
    }
    let parts: Vec<&str> = s.split(':').collect();
    let secs = match parts.len() {
        3 => {
            let h: f64 = parts[0].parse().ok()?;
            let m: f64 = parts[1].parse().ok()?;
            let sec: f64 = parts[2].parse().ok()?;
            h * 3600.0 + m * 60.0 + sec
        }
        2 => {
            let m: f64 = parts[0].parse().ok()?;
            let sec: f64 = parts[1].parse().ok()?;
            m * 60.0 + sec
        }
        1 => parts[0].parse::<f64>().ok()?,
        _ => return None,
    };
    if secs.is_finite() && secs >= 0.0 {
        Some(secs)
    } else {
        None
    }
}

pub fn format_secs_hms(secs: f64) -> String {
    let total = secs.max(0.0).round() as u64;
    format!(
        "{:02}:{:02}:{:02}",
        total / 3600,
        (total % 3600) / 60,
        total % 60
    )
}

pub fn format_hms_input(secs: f64) -> String {
    let clamped = secs.max(0.0);
    let rounded_ms = (clamped * 1000.0).round() as u64;
    let ms = rounded_ms % 1000;
    let total_s = rounded_ms / 1000;
    let h = total_s / 3600;
    let m = (total_s % 3600) / 60;
    let s = total_s % 60;
    if !(50..=950).contains(&ms) {
        let whole = clamped.round() as u64;
        format!("{:02}:{:02}:{:02}", whole / 3600, (whole % 3600) / 60, whole % 60)
    } else {
        format!("{:02}:{:02}:{:02}.{:03}", h, m, s, ms)
    }
}

pub fn format_trim_precise(secs: f64) -> String {
    let clamped = secs.max(0.0);
    let total_ms = (clamped * 1000.0).round() as u64;
    let ms = total_ms % 1000;
    let total_s = total_ms / 1000;
    let s = total_s % 60;
    let m = (total_s / 60) % 60;
    let h = total_s / 3600;
    if h > 0 {
        format!("{}:{:02}:{:02}.{:03}", h, m, s, ms)
    } else {
        format!("{:02}:{:02}.{:03}", m, s, ms)
    }
}

pub fn format_trim_hms_parts(secs: f64) -> (String, String, String) {
    let total = ((secs.max(0.0) * 1000.0).round() as u64) / 1000;
    (
        format!("{:02}", total / 3600),
        format!("{:02}", (total % 3600) / 60),
        format!("{:02}", total % 60),
    )
}

pub fn seek_frame_bucket_key(secs: f64, duration: f64) -> u64 {
    let step = if duration <= 180.0 { 0.5 } else { 1.0 };
    (secs.max(0.0) / step).round() as u64
}

pub fn format_with_commas(n: u64) -> String {
    let s = n.to_string();
    let bytes = s.as_bytes();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, &b) in bytes.iter().enumerate() {
        if i > 0 && (bytes.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(b as char);
    }
    out
}

pub fn parse_rational_fps(raw: &str) -> Option<f64> {
    let s = raw.trim();
    if s.is_empty() || s == "0/0" || s.eq_ignore_ascii_case("N/A") {
        return None;
    }
    let fps = if let Some((num, den)) = s.split_once('/') {
        let n: f64 = num.trim().parse().ok()?;
        let d: f64 = den.trim().parse().ok()?;
        if d <= 0.0 {
            return None;
        }
        n / d
    } else {
        s.parse::<f64>().ok()?
    };
    if fps.is_finite() && fps > 0.5 && fps <= 240.0 {
        Some(fps)
    } else {
        None
    }
}

/// Decodes an image buffer with strict allocation/dimension limits so oversized thumbnails
/// cannot cause large memory spikes, and skips redundant resizing when already 320x180.
#[cfg(not(target_os = "android"))]
fn decode_capped_thumbnail(bytes: &[u8], max_width: u32, max_height: u32, max_alloc_bytes: u64) -> Option<egui::ColorImage> {
    let mut reader = image::ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(max_width);
    limits.max_image_height = Some(max_height);
    limits.max_alloc = Some(max_alloc_bytes);
    reader.limits(limits);

    let decoded = reader.decode().ok()?;
    let rgba = if decoded.width() == 320 && decoded.height() == 180 {
        decoded.to_rgba8()
    } else {
        decoded
            .resize_to_fill(320, 180, image::imageops::FilterType::Triangle)
            .to_rgba8()
    };
    Some(egui::ColorImage::from_rgba_unmultiplied(
        [rgba.width() as usize, rgba.height() as usize],
        rgba.as_raw(),
    ))
}

#[cfg(not(target_os = "android"))]
/// Only network stream URLs are probed; local paths, `pipe:`, and device names are rejected.
fn is_http_url(url: &str) -> bool {
    let trimmed = url.trim();
    trimmed.starts_with("http://") || trimmed.starts_with("https://")
}

/// Builds the `--downloader-args` value for a time-sliced yt-dlp download.
///
/// Malformed times and empty/inverted ranges are rejected before the value reaches the
/// command line, and accepted times are re-emitted in canonical `HH:MM:SS[.mmm]` form so
/// raw user text never becomes part of an ffmpeg argument.
pub fn build_ffmpeg_input_args(start_t: &str, end_t: &str) -> Result<Option<String>, String> {
    let start_raw = start_t.trim();
    let end_raw = end_t.trim();
    if start_raw.is_empty() && end_raw.is_empty() {
        return Ok(None);
    }

    let start_secs = if start_raw.is_empty() {
        None
    } else {
        Some(parse_hms_to_secs(start_raw).ok_or("invalid start time; use seconds or HH:MM:SS")?)
    };
    let end_secs = if end_raw.is_empty() {
        None
    } else {
        Some(parse_hms_to_secs(end_raw).ok_or("invalid end time; use seconds or HH:MM:SS")?)
    };
    if let (Some(start), Some(end)) = (start_secs, end_secs) {
        if start >= end {
            return Err("start time must be before end time".to_string());
        }
    }

    let mut args = String::from("ffmpeg_i:");
    if let Some(start) = start_secs {
        args.push_str("-ss ");
        args.push_str(&format_hms_input(start));
    }
    if let Some(end) = end_secs {
        if start_secs.is_some() {
            args.push(' ');
        }
        args.push_str("-to ");
        args.push_str(&format_hms_input(end));
    }
    Ok(Some(args))
}

#[cfg(not(target_os = "android"))]
fn run_ffmpeg_single_frame(
    input_url: &str,
    seek_secs: f64,
    cancel_flag: &AtomicBool,
    active_pid: &Arc<Mutex<Option<u32>>>,
) -> Option<egui::ColorImage> {
    if !is_http_url(input_url) || cancel_flag.load(Ordering::SeqCst) {
        return None;
    }
    let seek_arg = format!("{:.3}", seek_secs.max(0.0));
    let mut cmd = deps::tool_command(Tool::Ffmpeg);
    cmd.args([
        "-hide_banner",
        "-loglevel",
        "error",
        "-nostdin",
        "-rw_timeout",
        "8000000",
        "-user_agent",
        CHROME_UA,
        "-headers",
        "Origin: https://kick.com\r\nReferer: https://kick.com/\r\n",
        "-ss",
        &seek_arg,
        "-i",
        input_url,
        "-an",
        "-sn",
        "-dn",
        "-frames:v",
        "1",
        "-vf",
        "scale=320:180:force_original_aspect_ratio=increase,crop=320:180",
        "-f",
        "image2pipe",
        "-vcodec",
        "mjpeg",
        "-q:v",
        "6",
        "pipe:1",
    ])
    .stdin(Stdio::null())
    .stdout(Stdio::piped())
    .stderr(Stdio::null());

    #[cfg(target_os = "windows")]
    cmd.creation_flags(CREATE_NO_WINDOW);

    let mut child = cmd.spawn().ok()?;
    let pid = child.id();
    if let Ok(mut guard) = active_pid.lock() {
        *guard = Some(pid);
    }

    if cancel_flag.load(Ordering::SeqCst) {
        let _ = child.kill();
        let _ = child.wait();
        if let Ok(mut guard) = active_pid.lock() {
            if *guard == Some(pid) {
                *guard = None;
            }
        }
        return None;
    }

    let mut jpeg_bytes: Vec<u8> = Vec::with_capacity(24 * 1024);
    if let Some(mut stdout) = child.stdout.take() {
        let mut buf = [0u8; 8192];
        while let Ok(n) = stdout.read(&mut buf) {
            if n == 0 || cancel_flag.load(Ordering::SeqCst) {
                break;
            }
            if jpeg_bytes.len() + n <= 4 * 1024 * 1024 {
                jpeg_bytes.extend_from_slice(&buf[..n]);
            } else {
                break;
            }
        }
    }

    if cancel_flag.load(Ordering::SeqCst) {
        let _ = child.kill();
    }
    let status = child.wait().ok();
    if let Ok(mut guard) = active_pid.lock() {
        if *guard == Some(pid) {
            *guard = None;
        }
    }

    if cancel_flag.load(Ordering::SeqCst) || jpeg_bytes.is_empty() {
        return None;
    }
    if let Some(st) = status {
        if !st.success() && jpeg_bytes.len() < 256 {
            return None;
        }
    }

    decode_capped_thumbnail(&jpeg_bytes, 640, 360, 2 * 1024 * 1024)
}

#[cfg(not(target_os = "android"))]
pub fn fetch_seek_preview_frame(
    m3u8_url: &str,
    preview_stream_url: Option<&str>,
    preview_segments: &[HlsSegmentEntry],
    duration_secs: Option<f64>,
    target_secs: f64,
    cancel_flag: &AtomicBool,
    active_pid: &Arc<Mutex<Option<u32>>>,
) -> Option<egui::ColorImage> {
    let clamped = match duration_secs {
        Some(d) if d > 0.6 => target_secs.clamp(0.0, d - 0.5),
        _ => target_secs.max(0.0),
    };

    // Fast path: direct single MPEG-TS segment lookup (avoids re-downloading multi-hour playlists)
    if !preview_segments.is_empty() {
        let idx = preview_segments
            .partition_point(|s| s.start_secs <= clamped)
            .saturating_sub(1);
        if let Some(seg) = preview_segments.get(idx) {
            let local_offset = (clamped - seg.start_secs)
                .max(0.0)
                .min((seg.duration_secs - 0.1).max(0.0));
            if let Some(img) = run_ffmpeg_single_frame(&seg.url, local_offset, cancel_flag, active_pid)
            {
                return Some(img);
            }
            if cancel_flag.load(Ordering::SeqCst) {
                return None;
            }
        }
    }

    let primary_url = preview_stream_url.unwrap_or(m3u8_url);
    if let Some(img) = run_ffmpeg_single_frame(primary_url, clamped, cancel_flag, active_pid) {
        return Some(img);
    }
    if cancel_flag.load(Ordering::SeqCst) {
        return None;
    }

    if primary_url != m3u8_url {
        return run_ffmpeg_single_frame(m3u8_url, clamped, cancel_flag, active_pid);
    }
    None
}

#[cfg(not(target_os = "android"))]
pub fn fetch_thumbnail_color_image(url: &str) -> Option<egui::ColorImage> {
    let trimmed = url.trim();
    if !(trimmed.starts_with("https://") || trimmed.starts_with("http://")) {
        return None;
    }
    let client = shared_http_client().ok()?;
    let resp = client
        .get(trimmed)
        .header("Origin", "https://kick.com")
        .header("Referer", "https://kick.com/")
        .send()
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let bytes = resp.bytes().ok()?;
    if bytes.is_empty() || bytes.len() > 6 * 1024 * 1024 {
        return None;
    }
    // Cap decoded image dimensions (<= 2560x1440) and allocation (<= 16 MiB) before pixel decoding.
    decode_capped_thumbnail(&bytes, 2560, 1440, 16 * 1024 * 1024)
}

pub fn compute_effective_slice_secs(
    full_secs: Option<f64>,
    start_t: &str,
    end_t: &str,
) -> (Option<f64>, bool) {
    let start_secs = parse_hms_to_secs(start_t);
    let end_secs = parse_hms_to_secs(end_t);
    let is_sliced = start_secs.is_some() || end_secs.is_some();
    let effective = match (start_secs, end_secs, full_secs) {
        (Some(s), Some(e), Some(full)) if e.min(full) > s => Some(e.min(full) - s),
        (Some(s), Some(e), None) if e > s => Some(e - s),
        (None, Some(e), Some(full)) if e > 0.0 => Some(e.min(full)),
        (None, Some(e), None) if e > 0.0 => Some(e),
        (Some(s), None, Some(full)) if full > s => Some(full - s),
        (None, None, Some(full)) if full > 0.0 => Some(full),
        _ => full_secs.filter(|&d| d > 0.0),
    };
    (effective, is_sliced)
}

pub fn estimate_download_size_bytes(
    meta: &ExtractedVodMeta,
    res: Resolution,
    start_t: &str,
    end_t: &str,
) -> Option<u64> {
    let (effective_secs, _) = compute_effective_slice_secs(meta.duration_secs, start_t, end_t);
    let dur = effective_secs.filter(|&d| d > 0.0)?;
    let bandwidth_bps = if res == Resolution::AudioOnly {
        128_000u64
    } else {
        if meta.variants.is_empty() {
            return None;
        }
        let (max_h, max_fps): (Option<u32>, Option<f64>) = match res {
            Resolution::R1080p60 => (Some(1080), Some(60.5)),
            Resolution::R1080p => (Some(1080), None),
            Resolution::R720p60 => (Some(720), Some(60.5)),
            Resolution::R720p => (Some(720), None),
            Resolution::R480p => (Some(480), None),
            Resolution::R360p => (Some(360), None),
            Resolution::AudioOnly => (None, None),
        };
        let chosen = meta
            .variants
            .iter()
            .find(|v| {
                let h_ok = max_h.map(|mh| v.height == 0 || v.height <= mh).unwrap_or(true);
                let f_ok = match (max_fps, v.fps) {
                    (Some(mf), Some(vf)) => vf <= mf,
                    _ => true,
                };
                h_ok && f_ok
            })
            .or_else(|| meta.variants.first())?;
        if chosen.bandwidth_bps == 0 {
            return None;
        }
        chosen.bandwidth_bps
    };
    Some(((bandwidth_bps as f64 / 8.0) * dur).round() as u64)
}

#[cfg(not(target_os = "android"))]
pub fn probe_with_ffprobe(url: &str) -> StreamProbeInfo {
    let mut info = StreamProbeInfo::default();
    if !is_http_url(url) {
        return info;
    }
    let mut cmd = deps::tool_command(Tool::Ffprobe);
    cmd.args([
        "-v",
        "error",
        "-rw_timeout",
        "8000000",
        "-user_agent",
        CHROME_UA,
        "-headers",
        "Origin: https://kick.com\r\nReferer: https://kick.com/\r\n",
        "-select_streams",
        "v:0",
        "-show_entries",
        "stream=nb_frames,avg_frame_rate,r_frame_rate,duration:format=duration",
        "-of",
        "default=noprint_wrappers=1",
        url,
    ])
    .stdin(Stdio::null())
    .stdout(Stdio::piped())
    .stderr(Stdio::null());

    #[cfg(target_os = "windows")]
    cmd.creation_flags(CREATE_NO_WINDOW);

    let Ok(out) = cmd.output() else {
        return info;
    };
    if !out.status.success() {
        return info;
    }

    let text = String::from_utf8_lossy(&out.stdout);
    let mut avg_fps: Option<f64> = None;
    let mut r_fps: Option<f64> = None;

    for raw_line in text.lines() {
        let line = raw_line.trim();
        if let Some((k, v)) = line.split_once('=') {
            match k.trim() {
                "nb_frames" => {
                    if let Ok(n) = v.trim().parse::<u64>() {
                        if n > 0 {
                            info.total_frames = Some(n);
                            info.exact_frame_count = true;
                        }
                    }
                }
                "avg_frame_rate" => {
                    if avg_fps.is_none() {
                        avg_fps = parse_rational_fps(v);
                    }
                }
                "r_frame_rate" => {
                    if r_fps.is_none() {
                        r_fps = parse_rational_fps(v);
                    }
                }
                "duration" => {
                    if let Ok(d) = v.trim().parse::<f64>() {
                        if d.is_finite() && d > 0.0 && info.duration_secs.is_none() {
                            info.duration_secs = Some(d);
                        }
                    }
                }
                _ => {}
            }
        }
    }

    info.fps = avg_fps.or(r_fps);
    info
}

pub fn probe_stream_for_progress(
    stream_url: &str,
    res: Resolution,
    api_duration_secs: Option<f64>,
    start_t: &str,
    end_t: &str,
    tx: &Sender<WorkerEvent>,
) -> ProgressTarget {
    let audio_only = res == Resolution::AudioOnly;
    let mut probe = if stream_url.to_ascii_lowercase().contains(".m3u8") {
        probe_hls_stream(stream_url, res)
    } else {
        StreamProbeInfo::default()
    };

    let needs_ffprobe = probe.duration_secs.is_none()
        || (!audio_only && probe.fps.is_none() && probe.total_frames.is_none());
    #[cfg(not(target_os = "android"))]
    if needs_ffprobe {
        let fp = probe_with_ffprobe(stream_url);
        if probe.duration_secs.is_none() {
            probe.duration_secs = fp.duration_secs;
        }
        if probe.fps.is_none() {
            probe.fps = fp.fps;
        }
        if probe.total_frames.is_none() {
            probe.total_frames = fp.total_frames;
            probe.exact_frame_count = fp.exact_frame_count;
        }
    }
    #[cfg(target_os = "android")]
    let _ = needs_ffprobe;

    let start_secs = parse_hms_to_secs(start_t);
    let end_secs = parse_hms_to_secs(end_t);
    let is_sliced = start_secs.is_some() || end_secs.is_some();

    let full_duration = probe.duration_secs.or(api_duration_secs);
    let target_duration_secs = match (start_secs, end_secs, full_duration) {
        (Some(s), Some(e), Some(full)) if e.min(full) > s => Some(e.min(full) - s),
        (Some(s), Some(e), None) if e > s => Some(e - s),
        (None, Some(e), Some(full)) if e > 0.0 => Some(e.min(full)),
        (None, Some(e), None) if e > 0.0 => Some(e),
        (Some(s), None, Some(full)) if full > s => Some(full - s),
        (None, None, Some(full)) if full > 0.0 => Some(full),
        _ => full_duration.filter(|&d| d > 0.0),
    };

    let exact_frame_count = !audio_only && !is_sliced && probe.exact_frame_count;
    let total_frames = if audio_only {
        None
    } else if exact_frame_count {
        probe.total_frames
    } else {
        match (target_duration_secs, probe.fps) {
            (Some(d), Some(fps)) if d > 0.0 && fps > 0.0 => Some((d * fps).round() as u64),
            _ => None,
        }
    };

    let label = if is_sliced {
        "Slice target"
    } else {
        "Stream target"
    };
    match (target_duration_secs, total_frames, probe.fps) {
        (Some(d), Some(tf), Some(fps)) => {
            let _ = tx.send(WorkerEvent::Log(format!(
                "[progress] {}: {} ({} frames @ {:.2} fps)",
                label,
                format_secs_hms(d),
                format_with_commas(tf),
                fps
            )));
        }
        (Some(d), Some(tf), None) => {
            let _ = tx.send(WorkerEvent::Log(format!(
                "[progress] {}: {} ({} frames)",
                label,
                format_secs_hms(d),
                format_with_commas(tf)
            )));
        }
        (Some(d), None, _) => {
            let _ = tx.send(WorkerEvent::Log(format!(
                "[progress] {}: {}",
                label,
                format_secs_hms(d)
            )));
        }
        (None, Some(tf), _) => {
            let _ = tx.send(WorkerEvent::Log(format!(
                "[progress] {}: {} frames",
                label,
                format_with_commas(tf)
            )));
        }
        (None, None, _) => {}
    }

    ProgressTarget {
        duration_secs: target_duration_secs,
        fps: probe.fps,
        total_frames,
        exact_frame_count,
        start_secs,
        end_secs,
        audio_only,
    }
}

pub fn read_cr_lf_lines<R: Read, F: FnMut(String) -> bool>(reader: R, mut on_line: F) {
    /// Malformed ffmpeg output must not grow memory without limit.
    const MAX_LINE_BYTES: usize = 64 * 1024;
    let mut br = BufReader::new(reader);
    let mut buf = [0u8; 4096];
    let mut line_bytes: Vec<u8> = Vec::with_capacity(256);

    while let Ok(n) = br.read(&mut buf) {
        if n == 0 {
            break;
        }
        for &b in &buf[..n] {
            if b == b'\r' || b == b'\n' {
                if !line_bytes.is_empty() {
                    let s = String::from_utf8_lossy(&line_bytes).trim().to_string();
                    line_bytes.clear();
                    if !s.is_empty() && !on_line(s) {
                        return;
                    }
                }
            } else {
                if line_bytes.len() < MAX_LINE_BYTES {
                    line_bytes.push(b);
                }
            }
        }
    }
    if !line_bytes.is_empty() {
        let s = String::from_utf8_lossy(&line_bytes).trim().to_string();
        if !s.is_empty() {
            let _ = on_line(s);
        }
    }
}

pub fn extract_ffmpeg_field<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    let mut search = line;
    while let Some(pos) = search.find(key) {
        let boundary_ok = pos == 0 || search.as_bytes()[pos - 1].is_ascii_whitespace();
        let after = &search[pos + key.len()..];
        if boundary_ok {
            let val = after.split_whitespace().next()?;
            return Some(val);
        }
        search = after;
    }
    None
}

pub fn parse_ffmpeg_header_duration(line: &str) -> Option<f64> {
    let idx = line.find("Duration:")?;
    let rest = line[idx + "Duration:".len()..].trim_start();
    let token = rest.split(&[',', ' '][..]).next()?;
    parse_hms_to_secs(token)
}

pub fn parse_ffmpeg_header_fps(line: &str) -> Option<f64> {
    if !line.contains("Video:") {
        return None;
    }
    for marker in [" fps", " tbr"] {
        if let Some(pos) = line.find(marker) {
            let before = line[..pos].trim_end();
            let token = before
                .rsplit(&[',', ' '][..])
                .next()
                .unwrap_or("")
                .trim();
            if let Ok(fps) = token.parse::<f64>() {
                if fps.is_finite() && fps > 0.5 && fps <= 240.0 {
                    return Some(fps);
                }
            }
        }
    }
    None
}

pub fn compute_ffmpeg_progress(
    line: &str,
    target: &ProgressTarget,
) -> (Option<f32>, String) {
    let cur_frame = extract_ffmpeg_field(line, "frame=").and_then(|v| v.parse::<u64>().ok());
    let cur_time = extract_ffmpeg_field(line, "time=").and_then(parse_hms_to_secs);
    let speed = extract_ffmpeg_field(line, "speed=")
        .filter(|s| !s.eq_ignore_ascii_case("N/A"));

    let frame_ratio = match (cur_frame, target.total_frames) {
        (Some(f), Some(tf)) if tf > 0 => Some((f as f64 / tf as f64).clamp(0.0, 0.999)),
        _ => None,
    };
    let time_ratio = match (cur_time, target.duration_secs) {
        (Some(t), Some(td)) if td > 0.0 => Some((t / td).clamp(0.0, 0.999)),
        _ => None,
    };

    let ratio = if target.exact_frame_count {
        frame_ratio.or(time_ratio)
    } else {
        time_ratio
            .filter(|&r| r > 0.0)
            .or(frame_ratio)
            .or(time_ratio)
    }
    .map(|r| r as f32);

    let mut parts: Vec<String> = Vec::with_capacity(3);
    match (cur_frame, target.total_frames) {
        (Some(f), Some(tf)) if tf > 0 => {
            parts.push(format!(
                "Frame {} / {}",
                format_with_commas(f),
                format_with_commas(tf)
            ));
        }
        (Some(f), None) if f > 0 => {
            parts.push(format!("Frame {}", format_with_commas(f)));
        }
        _ => {}
    }

    match (cur_time, target.duration_secs) {
        (Some(t), Some(td)) if td > 0.0 => {
            parts.push(format!("{} / {}", format_secs_hms(t), format_secs_hms(td)));
        }
        (Some(t), None) => {
            parts.push(format_secs_hms(t));
        }
        _ => {}
    }

    if let Some(sp) = speed {
        parts.push(sp.to_string());
    }

    let status_text = if parts.is_empty() {
        line.to_string()
    } else {
        parts.join(" · ")
    };

    (ratio, status_text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_hms_and_slice_calculations() {
        assert_eq!(parse_hms_to_secs("01:02:03.5"), Some(3723.5));
        assert_eq!(parse_hms_to_secs("02:30"), Some(150.0));
        assert_eq!(parse_hms_to_secs("45"), Some(45.0));
        assert_eq!(parse_hms_to_secs("N/A"), None);
        assert_eq!(parse_hms_to_secs("-5"), None);

        assert_eq!(
            compute_effective_slice_secs(Some(3600.0), "00:10:00", "00:25:00"),
            (Some(900.0), true)
        );
        assert_eq!(
            compute_effective_slice_secs(Some(3600.0), "", ""),
            (Some(3600.0), false)
        );
    }

    #[test]
    fn parse_rational_fps_and_ffmpeg_fields() {
        assert!((parse_rational_fps("60000/1001").unwrap() - 59.94005994).abs() < 1e-4);
        assert_eq!(parse_rational_fps("0/0"), None);
        assert_eq!(
            extract_ffmpeg_field("frame= 1234 fps= 60 time=00:00:20.50 speed=2.1x", "frame="),
            Some("1234")
        );
        assert_eq!(
            extract_ffmpeg_field("frame= 1234 fps= 60 time=00:00:20.50 speed=2.1x", "speed="),
            Some("2.1x")
        );
    }

    #[test]
    fn slice_clamps_end_to_stream_duration() {
        // start=100s, end=5000s, full=200s -> the reachable slice is 100s, not 200s.
        assert_eq!(
            compute_effective_slice_secs(Some(200.0), "00:01:40", "01:23:20"),
            (Some(100.0), true)
        );

        let mut target = ProgressTarget {
            duration_secs: None,
            fps: None,
            total_frames: None,
            exact_frame_count: false,
            start_secs: Some(100.0),
            end_secs: Some(5000.0),
            audio_only: false,
        };
        target.update_from_stream_duration(200.0);
        assert_eq!(target.duration_secs, Some(100.0));
    }

    #[test]
    fn read_cr_lf_lines_caps_line_length() {
        let mut input = vec![b'a'; 100 * 1024];
        input.push(b'\n');
        input.extend_from_slice(b"tail\n");

        let mut lines = Vec::new();
        read_cr_lf_lines(&input[..], |line| {
            lines.push(line);
            true
        });

        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].len(), 64 * 1024);
        assert_eq!(lines[1], "tail");
    }

    #[test]
    fn validated_ff_args_use_canonical_times() {
        assert_eq!(build_ffmpeg_input_args("", ""), Ok(None));
        assert_eq!(
            build_ffmpeg_input_args("100", "01:23:20"),
            Ok(Some("ffmpeg_i:-ss 00:01:40 -to 01:23:20".to_string()))
        );
        assert_eq!(
            build_ffmpeg_input_args("00:01:40", ""),
            Ok(Some("ffmpeg_i:-ss 00:01:40".to_string()))
        );
        assert!(build_ffmpeg_input_args("abc", "").is_err());
        assert!(build_ffmpeg_input_args("00:02:00", "00:01:00").is_err());
    }
}
