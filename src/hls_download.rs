use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use crate::config::Resolution;
use crate::hls::{
    fetch_text_with_kick_headers, parse_m3u8_attr, parse_master_playlist, resolve_relative_url,
    select_media,
};
use crate::model::CHROME_UA;

/// Connect deadline only: direct MP4 bodies and paused live streams legitimately
/// run far longer than the 12s extraction timeout.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
/// Per-HLS-segment cap, not a cap on the whole download.
const SEGMENT_TIMEOUT: Duration = Duration::from_secs(30);
const SEGMENT_ATTEMPTS: usize = 3;
const SEGMENT_WORKERS: usize = 8;
/// Reorder window: bounds out-of-order segment bytes held in memory.
const REORDER_WINDOW: usize = 32;

struct MediaSegment {
    url: String,
    start_secs: f64,
    duration_secs: f64,
    /// Inclusive HTTP `Range: bytes=start-end`.
    byte_range: Option<(u64, u64)>,
}

struct ParsedPlaylist {
    init_map_url: Option<String>,
    segments: Vec<MediaSegment>,
}

/// Holds out-of-order segment results until they can be written strictly in
/// playlist order.
struct ReorderBuffer {
    next: usize,
    pending: BTreeMap<usize, Vec<u8>>,
}

impl ReorderBuffer {
    fn new() -> Self {
        Self {
            next: 0,
            pending: BTreeMap::new(),
        }
    }

    fn push(&mut self, index: usize, bytes: Vec<u8>) {
        self.pending.insert(index, bytes);
    }

    fn pop_ready(&mut self) -> Option<(usize, Vec<u8>)> {
        let seq = self.next;
        let bytes = self.pending.remove(&seq)?;
        self.next = seq + 1;
        Some((seq, bytes))
    }
}

fn pick_variant_urls(
    master_url: &str,
    master_text: &str,
    res: Resolution,
) -> (String, Option<String>) {
    if !master_text.contains("#EXT-X-STREAM-INF:") {
        return (master_url.to_string(), None);
    }
    let playlist = parse_master_playlist(master_text);
    if playlist.variants.is_empty() {
        return (master_url.to_string(), None);
    }
    match select_media(&playlist, res) {
        Some(selected) => (
            resolve_relative_url(master_url, &selected.uri),
            selected
                .audio_uri
                .map(|uri| resolve_relative_url(master_url, &uri)),
        ),
        None => (master_url.to_string(), None),
    }
}

fn wait_if_paused(
    pause_flag: &AtomicBool,
    cancel_flag: &AtomicBool,
    abort_flag: Option<&AtomicBool>,
) -> Result<Duration, String> {
    let mut paused = Duration::ZERO;
    loop {
        if cancel_flag.load(Ordering::SeqCst) {
            return Err("Canceled by user".to_string());
        }
        if abort_flag
            .map(|a| a.load(Ordering::SeqCst))
            .unwrap_or(false)
        {
            return Err("Download aborted".to_string());
        }
        if !pause_flag.load(Ordering::SeqCst) {
            return Ok(paused);
        }
        thread::sleep(Duration::from_millis(120));
        paused += Duration::from_millis(120);
    }
}

/// Samples the user pause flag from the coordinator thread and accumulates the
/// wall-clock time spent paused. Exactly one owner may sample: every worker
/// blocks in `wait_if_paused`, so summing per-worker durations counted the same
/// pause once per worker.
fn sample_pause(pause_flag: &AtomicBool, open_since: &mut Option<Instant>, total: &mut Duration) {
    let now = Instant::now();
    if pause_flag.load(Ordering::SeqCst) {
        open_since.get_or_insert(now);
    } else if let Some(started) = open_since.take() {
        *total += now.saturating_duration_since(started);
    }
}

fn format_bytes(bytes: u64) -> String {
    let mb = bytes as f64 / (1024.0 * 1024.0);
    if mb >= 1024.0 {
        format!("{:.2} GB", mb / 1024.0)
    } else {
        format!("{:.1} MB", mb)
    }
}

/// Dedicated download client: pooled, no short total request timeout.
fn download_client() -> Result<&'static reqwest::blocking::Client, String> {
    static CLIENT: OnceLock<Result<reqwest::blocking::Client, String>> = OnceLock::new();
    CLIENT
        .get_or_init(|| {
            reqwest::blocking::Client::builder()
                .user_agent(CHROME_UA)
                .connect_timeout(CONNECT_TIMEOUT)
                .pool_max_idle_per_host(16)
                .build()
                .map_err(|e| e.to_string())
        })
        .as_ref()
        .map_err(|e| e.clone())
}

fn kick_get(
    client: &reqwest::blocking::Client,
    url: &str,
) -> reqwest::blocking::RequestBuilder {
    client
        .get(url)
        .header("Origin", "https://kick.com")
        .header("Referer", "https://kick.com/")
}

fn remove_partial(path: &Path) {
    let _ = fs::remove_file(path);
}

fn download_direct_file<F, L>(
    url: &str,
    output_path: &Path,
    pause_flag: &Arc<AtomicBool>,
    cancel_flag: &Arc<AtomicBool>,
    on_progress: &mut F,
    on_log: &mut L,
) -> Result<(), String>
where
    F: FnMut(f32, &str),
    L: FnMut(&str),
{
    let result = download_direct_file_inner(
        url,
        output_path,
        pause_flag,
        cancel_flag,
        on_progress,
        on_log,
    );
    if result.is_err() {
        remove_partial(output_path);
    }
    result
}

fn download_direct_file_inner<F, L>(
    url: &str,
    output_path: &Path,
    pause_flag: &Arc<AtomicBool>,
    cancel_flag: &Arc<AtomicBool>,
    on_progress: &mut F,
    on_log: &mut L,
) -> Result<(), String>
where
    F: FnMut(f32, &str),
    L: FnMut(&str),
{
    let client = download_client()?;
    on_log(&format!("[download] Direct stream download: {}", url));
    let mut resp = kick_get(client, url)
        .send()
        .map_err(|e| format!("HTTP request failed: {}", e))?;
    if !resp.status().is_success() {
        return Err(format!("HTTP error {}", resp.status().as_u16()));
    }

    let total_bytes = resp.content_length();
    let mut file =
        File::create(output_path).map_err(|e| format!("Cannot create output file: {}", e))?;
    let mut buf = [0u8; 64 * 1024];
    let mut downloaded: u64 = 0;
    let start_time = Instant::now();
    let mut paused_total = Duration::ZERO;
    let mut last_report = Instant::now();

    loop {
        paused_total += wait_if_paused(pause_flag, cancel_flag, None)?;
        let n = resp
            .read(&mut buf)
            .map_err(|e| format!("Stream read error: {}", e))?;
        if n == 0 {
            break;
        }
        file.write_all(&buf[..n])
            .map_err(|e| format!("Disk write error: {}", e))?;
        downloaded += n as u64;

        if last_report.elapsed() >= Duration::from_millis(200) {
            let elapsed = start_time
                .elapsed()
                .saturating_sub(paused_total)
                .as_secs_f64()
                .max(0.1);
            let speed_mb = (downloaded as f64 / (1024.0 * 1024.0)) / elapsed;
            let (pct, status) = if let Some(total) = total_bytes.filter(|&t| t > 0) {
                let p = (downloaded as f64 / total as f64).clamp(0.0, 0.999) as f32;
                (
                    p,
                    format!(
                        "{:.1}% · {} / {} · {:.1} MB/s",
                        p * 100.0,
                        format_bytes(downloaded),
                        format_bytes(total),
                        speed_mb
                    ),
                )
            } else {
                (
                    0.0,
                    format!("{} · {:.1} MB/s", format_bytes(downloaded), speed_mb),
                )
            };
            on_progress(pct, &status);
            last_report = Instant::now();
        }
    }

    file.flush().map_err(|e| format!("Flush error: {}", e))?;
    on_progress(1.0, &format!("100.0% · {}", format_bytes(downloaded)));
    Ok(())
}

/// Parses a media playlist. Rejects every `#EXT-X-KEY` whose METHOD is not
/// `NONE`, records `#EXT-X-MAP` init segments and `#EXT-X-BYTERANGE` ranges.
fn parse_media_playlist(media_url: &str, media_text: &str) -> Result<ParsedPlaylist, String> {
    let mut init_map_url: Option<String> = None;
    let mut segments: Vec<MediaSegment> = Vec::new();
    let mut elapsed_secs = 0.0_f64;
    let mut pending_dur: Option<f64> = None;
    let mut pending_range: Option<(u64, u64)> = None;
    let mut range_end: u64 = 0;

    for raw_line in media_text.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        if let Some(attrs) = line.strip_prefix("#EXT-X-KEY:") {
            let method = parse_m3u8_attr(attrs, "METHOD").unwrap_or("");
            if !method.eq_ignore_ascii_case("NONE") {
                let shown = if method.is_empty() { "?" } else { method };
                return Err(format!(
                    "Encrypted HLS streams (#EXT-X-KEY METHOD={}) are not supported",
                    shown
                ));
            }
        } else if let Some(attrs) = line.strip_prefix("#EXT-X-MAP:") {
            if let Some(uri) = parse_m3u8_attr(attrs, "URI") {
                init_map_url = Some(resolve_relative_url(media_url, uri));
            }
        } else if let Some(rest) = line.strip_prefix("#EXT-X-BYTERANGE:") {
            let mut parts = rest.trim().split('@');
            if let Some(len) = parts.next().and_then(|s| s.parse::<u64>().ok()) {
                // ponytail: offset omitted -> continue after the previous range; no
                // per-resource tracking. Upgrade if playlists mix resources per range.
                let start = parts
                    .next()
                    .and_then(|s| s.parse::<u64>().ok())
                    .unwrap_or(range_end);
                let end = start.saturating_add(len).saturating_sub(1);
                pending_range = Some((start, end));
                range_end = start.saturating_add(len);
            }
        } else if let Some(rest) = line.strip_prefix("#EXTINF:") {
            let num_part = rest.split(',').next().unwrap_or("").trim();
            if let Ok(sec) = num_part.parse::<f64>() {
                if sec.is_finite() && sec > 0.0 {
                    pending_dur = Some(sec);
                }
            }
        } else if !line.starts_with('#') {
            let dur = pending_dur.take().unwrap_or(2.0);
            segments.push(MediaSegment {
                url: resolve_relative_url(media_url, line),
                start_secs: elapsed_secs,
                duration_secs: dur,
                byte_range: pending_range.take(),
            });
            elapsed_secs += dur;
        }
    }

    Ok(ParsedPlaylist {
        init_map_url,
        segments,
    })
}

/// Fetches one resource with retry/backoff, honoring pause and cancel.
fn fetch_bytes(
    client: &reqwest::blocking::Client,
    url: &str,
    byte_range: Option<(u64, u64)>,
    pause_flag: &AtomicBool,
    cancel_flag: &AtomicBool,
    abort_flag: &AtomicBool,
) -> Result<Vec<u8>, String> {
    let mut last_err = String::new();
    for attempt in 0..SEGMENT_ATTEMPTS {
        wait_if_paused(pause_flag, cancel_flag, Some(abort_flag))?;

        let mut request = kick_get(client, url).timeout(SEGMENT_TIMEOUT);
        if let Some((start, end)) = byte_range {
            request = request.header(reqwest::header::RANGE, format!("bytes={}-{}", start, end));
        }
        match request.send() {
            Ok(resp) => {
                let status = resp.status().as_u16();
                if !resp.status().is_success() {
                    last_err = format!("HTTP {}", status);
                } else {
                    match resp.bytes() {
                        Ok(bytes) => match byte_range {
                            Some(range) => match apply_range_response(status, bytes.to_vec(), range)
                            {
                                Ok(body) => return Ok(body),
                                Err(e) => last_err = e,
                            },
                            None => return Ok(bytes.to_vec()),
                        },
                        Err(e) => last_err = format!("Read error: {}", e),
                    }
                }
            }
            Err(e) => last_err = format!("Request error: {}", e),
        }
        if attempt + 1 < SEGMENT_ATTEMPTS {
            thread::sleep(Duration::from_millis(300 * (attempt as u64 + 1)));
        }
    }
    Err(last_err)
}

/// Applies HTTP Range semantics to a response body. A `200 OK` means the server
/// ignored `Range` and sent the whole resource, which must be sliced locally
/// instead of appended verbatim for every segment.
fn apply_range_response(
    status: u16,
    body: Vec<u8>,
    (start, end): (u64, u64),
) -> Result<Vec<u8>, String> {
    match status {
        206 => Ok(body),
        200 => {
            let len = body.len() as u64;
            if start > end || end >= len {
                return Err(format!(
                    "Range bytes={}-{} is outside the {}-byte response",
                    start, end, len
                ));
            }
            Ok(body[start as usize..=end as usize].to_vec())
        }
        other => Err(format!("HTTP {}", other)),
    }
}

fn download_media_playlist<F, L>(
    media_url: &str,
    media_text: &str,
    label: &str,
    start_secs: Option<f64>,
    end_secs: Option<f64>,
    output_path: &Path,
    pause_flag: &Arc<AtomicBool>,
    cancel_flag: &Arc<AtomicBool>,
    progress_base: f32,
    progress_span: f32,
    on_progress: &mut F,
    on_log: &mut L,
) -> Result<(), String>
where
    F: FnMut(f32, &str),
    L: FnMut(&str),
{
    let result = download_media_playlist_inner(
        media_url,
        media_text,
        label,
        start_secs,
        end_secs,
        output_path,
        pause_flag,
        cancel_flag,
        progress_base,
        progress_span,
        on_progress,
        on_log,
    );
    if result.is_err() {
        remove_partial(output_path);
    }
    result
}

#[allow(clippy::too_many_arguments)]
fn download_media_playlist_inner<F, L>(
    media_url: &str,
    media_text: &str,
    label: &str,
    start_secs: Option<f64>,
    end_secs: Option<f64>,
    output_path: &Path,
    pause_flag: &Arc<AtomicBool>,
    cancel_flag: &Arc<AtomicBool>,
    progress_base: f32,
    progress_span: f32,
    on_progress: &mut F,
    on_log: &mut L,
) -> Result<(), String>
where
    F: FnMut(f32, &str),
    L: FnMut(&str),
{
    let parsed = parse_media_playlist(media_url, media_text)?;
    if parsed.segments.is_empty() {
        return Err(format!("HLS {} playlist contains no media segments", label));
    }

    let selected: Vec<&MediaSegment> = parsed
        .segments
        .iter()
        .filter(|seg| {
            let seg_end = seg.start_secs + seg.duration_secs;
            let after_start = start_secs.map(|s| seg_end > s).unwrap_or(true);
            let before_end = end_secs.map(|e| seg.start_secs < e).unwrap_or(true);
            after_start && before_end
        })
        .collect();

    if selected.is_empty() {
        return Err("No HLS segments match the requested time range".to_string());
    }

    on_log(&format!(
        "[hls] Downloading {} {} of {} segments ({:.1}s total)",
        label,
        selected.len(),
        parsed.segments.len(),
        selected.iter().map(|s| s.duration_secs).sum::<f64>()
    ));

    let client = download_client()?;
    let mut out_file =
        File::create(output_path).map_err(|e| format!("Cannot create output file: {}", e))?;
    let mut total_bytes: u64 = 0;
    let download_start = Instant::now();
    let mut paused_total = Duration::ZERO;
    let mut pause_open_since: Option<Instant> = None;

    if let Some(map_url) = parsed.init_map_url {
        let bytes = fetch_bytes(
            client,
            &map_url,
            None,
            pause_flag,
            cancel_flag,
            &AtomicBool::new(false),
        )
        .map_err(|e| format!("Failed to fetch init segment: {}", e))?;
        out_file
            .write_all(&bytes)
            .map_err(|e| format!("Write error: {}", e))?;
        total_bytes += bytes.len() as u64;
        // A pause during the init fetch sits inside the measured window too.
        sample_pause(pause_flag, &mut pause_open_since, &mut paused_total);
    }

    let total_segs = selected.len();
    let mut last_report = Instant::now();
    let next_index = AtomicUsize::new(0);
    let written = AtomicUsize::new(0);
    let abort = AtomicBool::new(false);
    let (tx, rx) = mpsc::channel::<(usize, Result<Vec<u8>, String>)>();
    let mut reorder = ReorderBuffer::new();
    let mut received = 0usize;
    let mut fatal: Option<String> = None;
    let workers = SEGMENT_WORKERS.min(total_segs);

    thread::scope(|scope| -> Result<(), String> {
        for _ in 0..workers {
            let tx = tx.clone();
            let next_index = &next_index;
            let written = &written;
            let abort = &abort;
            let selected = &selected;
            scope.spawn(move || loop {
                if abort.load(Ordering::SeqCst) {
                    return;
                }
                let idx = next_index.fetch_add(1, Ordering::SeqCst);
                if idx >= total_segs {
                    return;
                }
                while idx >= written.load(Ordering::SeqCst) + REORDER_WINDOW {
                    if abort.load(Ordering::SeqCst) {
                        return;
                    }
                    thread::sleep(Duration::from_millis(5));
                }
                let segment = selected[idx];
                let result = fetch_bytes(
                    client,
                    &segment.url,
                    segment.byte_range,
                    pause_flag,
                    cancel_flag,
                    abort,
                );
                if result.is_err() {
                    abort.store(true, Ordering::SeqCst);
                }
                if tx.send((idx, result)).is_err() {
                    return;
                }
            });
        }
        drop(tx);

        while received < total_segs && fatal.is_none() {
            sample_pause(pause_flag, &mut pause_open_since, &mut paused_total);
            match rx.recv_timeout(Duration::from_millis(250)) {
                Ok((idx, Ok(bytes))) => {
                    received += 1;
                    reorder.push(idx, bytes);
                }
                Ok((_, Err(err))) => {
                    fatal = Some(format!("HLS segment download failed: {}", err));
                    abort.store(true, Ordering::SeqCst);
                    break;
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    if cancel_flag.load(Ordering::SeqCst) {
                        fatal = Some("Canceled by user".to_string());
                        abort.store(true, Ordering::SeqCst);
                        break;
                    }
                    continue;
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }

            while let Some((seq, bytes)) = reorder.pop_ready() {
                if let Err(e) = out_file.write_all(&bytes) {
                    abort.store(true, Ordering::SeqCst);
                    return Err(format!("Disk write error: {}", e));
                }
                total_bytes += bytes.len() as u64;
                written.store(seq + 1, Ordering::SeqCst);

                let done = seq + 1;
                if done == total_segs || last_report.elapsed() >= Duration::from_millis(180) {
                    let local_pct = (done as f32 / total_segs as f32).clamp(0.0, 1.0);
                    let overall_pct = (progress_base + local_pct * progress_span).clamp(0.0, 1.0);
                    let now = Instant::now();
                    let open_pause = pause_open_since
                        .map(|started| now.saturating_duration_since(started))
                        .unwrap_or_default();
                    let elapsed = now
                        .saturating_duration_since(download_start)
                        .saturating_sub(paused_total + open_pause)
                        .as_secs_f64()
                        .max(0.1);
                    let speed_mb = (total_bytes as f64 / (1024.0 * 1024.0)) / elapsed;
                    let status = format!(
                        "{:.1}% · {} {}/{} segs · {} · {:.1} MB/s",
                        overall_pct * 100.0,
                        label,
                        done,
                        total_segs,
                        format_bytes(total_bytes),
                        speed_mb
                    );
                    on_progress(overall_pct, &status);
                    last_report = Instant::now();
                }
            }
        }

        if let Some(err) = fatal.take() {
            return Err(err);
        }
        if received < total_segs {
            return Err(format!(
                "HLS download stopped after {}/{} segments",
                received, total_segs
            ));
        }
        Ok(())
    })?;

    out_file.flush().map_err(|e| format!("Flush error: {}", e))?;
    on_log(&format!(
        "[hls] {} complete: {} ({} segments)",
        label,
        format_bytes(total_bytes),
        total_segs
    ));
    Ok(())
}

/// Downloads an HLS stream (or direct media file) in pure Rust to `output_path`.
/// Supports resolution selection, separate `#EXT-X-MEDIA:TYPE=AUDIO` renditions,
/// `[start_secs, end_secs]` time slicing, pause, and cancel.
pub fn download_hls_to_file<F, L>(
    stream_url: &str,
    res: Resolution,
    start_secs: Option<f64>,
    end_secs: Option<f64>,
    output_path: &Path,
    pause_flag: &Arc<AtomicBool>,
    cancel_flag: &Arc<AtomicBool>,
    mut on_progress: F,
    mut on_log: L,
) -> Result<(), String>
where
    F: FnMut(f32, &str),
    L: FnMut(&str),
{
    if let Some(parent) = output_path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("Cannot create directory: {}", e))?;
    }

    if !stream_url.to_ascii_lowercase().contains(".m3u8") {
        return download_direct_file(
            stream_url,
            output_path,
            pause_flag,
            cancel_flag,
            &mut on_progress,
            &mut on_log,
        );
    }

    on_progress(0.0, "Fetching HLS playlist...");
    on_log(&format!("[hls] Fetching master playlist: {}", stream_url));
    let master_text = fetch_text_with_kick_headers(stream_url)
        .ok_or_else(|| "Failed to fetch HLS playlist".to_string())?;
    if !master_text.contains("#EXTM3U") {
        return Err("Invalid M3U8 playlist".to_string());
    }

    let (media_url, audio_url_opt) = pick_variant_urls(stream_url, &master_text, res);
    let media_text = if media_url == stream_url && !master_text.contains("#EXT-X-STREAM-INF:") {
        master_text
    } else {
        on_log(&format!("[hls] Selected variant: {}", media_url));
        fetch_text_with_kick_headers(&media_url)
            .ok_or_else(|| "Failed to fetch HLS variant playlist".to_string())?
    };

    let video_span = if audio_url_opt.is_some() { 0.80 } else { 1.0 };
    download_media_playlist(
        &media_url,
        &media_text,
        "video",
        start_secs,
        end_secs,
        output_path,
        pause_flag,
        cancel_flag,
        0.0,
        video_span,
        &mut on_progress,
        &mut on_log,
    )?;

    if let Some(audio_url) = audio_url_opt {
        on_log(&format!("[hls] Fetching separate audio track: {}", audio_url));
        let audio_text = fetch_text_with_kick_headers(&audio_url)
            .ok_or_else(|| "Failed to fetch HLS audio playlist".to_string())?;
        let audio_path = output_path.with_extension("audio.ts");
        if let Err(e) = download_media_playlist(
            &audio_url,
            &audio_text,
            "audio",
            start_secs,
            end_secs,
            &audio_path,
            pause_flag,
            cancel_flag,
            0.80,
            0.20,
            &mut on_progress,
            &mut on_log,
        ) {
            let _ = fs::remove_file(output_path);
            let _ = fs::remove_file(&audio_path);
            return Err(e);
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pick_variant_url_selects_matching_resolution() {
        let master = "#EXTM3U\n\
            #EXT-X-STREAM-INF:BANDWIDTH=6000000,RESOLUTION=1920x1080,FRAME-RATE=60.000\n\
            1080p60/playlist.m3u8\n\
            #EXT-X-STREAM-INF:BANDWIDTH=2500000,RESOLUTION=1280x720,FRAME-RATE=30.000\n\
            720p30/playlist.m3u8\n\
            #EXT-X-STREAM-INF:BANDWIDTH=900000,RESOLUTION=640x360,FRAME-RATE=30.000\n\
            360p30/playlist.m3u8\n";
        let base = "https://stream.kick.com/hls/master.m3u8";
        assert_eq!(
            pick_variant_urls(base, master, Resolution::R720p).0,
            "https://stream.kick.com/hls/720p30/playlist.m3u8"
        );
        assert_eq!(
            pick_variant_urls(base, master, Resolution::R1080p60).0,
            "https://stream.kick.com/hls/1080p60/playlist.m3u8"
        );
        assert_eq!(
            pick_variant_urls(base, master, Resolution::R360p).0,
            "https://stream.kick.com/hls/360p30/playlist.m3u8"
        );
    }

    #[test]
    fn parse_media_playlist_rejects_any_non_none_key() {
        let mixed = "#EXTM3U\n\
            #EXT-X-KEY:METHOD=NONE\n\
            #EXTINF:4.0,\n\
            a.ts\n\
            #EXT-X-KEY:METHOD=AES-128,URI=\"key.bin\"\n\
            #EXTINF:4.0,\n\
            b.ts\n";
        assert!(parse_media_playlist("https://cdn.test/hls/media.m3u8", mixed).is_err());

        let unencrypted = "#EXTM3U\n\
            #EXT-X-KEY:METHOD=NONE\n\
            #EXTINF:4.0,\n\
            a.ts\n";
        let parsed = parse_media_playlist("https://cdn.test/hls/media.m3u8", unencrypted).unwrap();
        assert_eq!(parsed.segments.len(), 1);
    }

    #[test]
    fn parse_media_playlist_extracts_byte_ranges() {
        let text = "#EXTM3U\n\
            #EXT-X-BYTERANGE:1000@0\n\
            #EXTINF:4.0,\n\
            video.mp4\n\
            #EXT-X-BYTERANGE:1000\n\
            #EXTINF:4.0,\n\
            video.mp4\n";
        let parsed = parse_media_playlist("https://cdn.test/hls/media.m3u8", text).unwrap();
        assert_eq!(parsed.segments.len(), 2);
        assert_eq!(parsed.segments[0].byte_range, Some((0, 999)));
        assert_eq!(parsed.segments[1].byte_range, Some((1000, 1999)));
        assert_eq!(parsed.segments[0].url, "https://cdn.test/hls/video.mp4");
    }

    #[test]
    fn reorder_buffer_emits_segments_strictly_in_playlist_order() {
        let mut buffer = ReorderBuffer::new();
        buffer.push(2, b"c".to_vec());
        buffer.push(0, b"a".to_vec());
        buffer.push(1, b"b".to_vec());

        let mut assembled = Vec::new();
        while let Some((index, bytes)) = buffer.pop_ready() {
            assert_eq!(index, assembled.len());
            assembled.extend_from_slice(&bytes);
        }
        assert_eq!(assembled, b"abc");
        assert!(buffer.pop_ready().is_none());
    }

    #[test]
    fn range_response_is_used_verbatim_sliced_or_rejected() {
        let full = b"0123456789".to_vec();

        // 206: server honored Range, body already is the slice -> unchanged.
        assert_eq!(
            apply_range_response(206, b"234".to_vec(), (2, 4)).unwrap(),
            b"234"
        );
        // 200: server ignored Range, slice the full resource.
        assert_eq!(
            apply_range_response(200, full.clone(), (2, 4)).unwrap(),
            b"234"
        );
        assert_eq!(
            apply_range_response(200, full.clone(), (0, 9)).unwrap(),
            b"0123456789"
        );
        // 200 out of bounds must fail instead of corrupting the output.
        assert!(apply_range_response(200, full.clone(), (5, 10)).is_err());
        assert!(apply_range_response(200, full.clone(), (0, 99)).is_err());
        assert!(apply_range_response(200, full.clone(), (6, 5)).is_err());
        // Any other status is rejected.
        assert!(apply_range_response(416, full, (0, 1)).is_err());
    }
}
