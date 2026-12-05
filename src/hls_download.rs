use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use crate::config::Resolution;
use crate::extract::shared_http_client;
use crate::hls::{
    fetch_text_with_kick_headers, infer_fps_from_variant_uri, parse_m3u8_attr, resolve_relative_url,
};

struct VariantCandidate {
    height: u32,
    fps: Option<f64>,
    bandwidth: u64,
    audio_group: Option<String>,
    uri: String,
}

struct AudioRendition {
    group_id: String,
    is_default: bool,
    uri: String,
}

struct MediaSegment {
    url: String,
    start_secs: f64,
    duration_secs: f64,
}

fn pick_variant_urls(
    master_url: &str,
    master_text: &str,
    res: Resolution,
) -> (String, Option<String>) {
    if !master_text.contains("#EXT-X-STREAM-INF:") {
        return (master_url.to_string(), None);
    }

    let mut audio_renditions: Vec<AudioRendition> = Vec::new();
    let mut variants: Vec<VariantCandidate> = Vec::new();
    let mut pending: Option<(u32, Option<f64>, u64, Option<String>)> = None;

    for raw_line in master_text.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        if let Some(attrs) = line.strip_prefix("#EXT-X-MEDIA:") {
            let media_type = parse_m3u8_attr(attrs, "TYPE").unwrap_or("");
            if media_type.eq_ignore_ascii_case("AUDIO") {
                if let Some(uri) = parse_m3u8_attr(attrs, "URI").filter(|u| !u.is_empty()) {
                    let group_id = parse_m3u8_attr(attrs, "GROUP-ID")
                        .unwrap_or("")
                        .to_string();
                    let is_default = parse_m3u8_attr(attrs, "DEFAULT")
                        .map(|d| d.eq_ignore_ascii_case("YES"))
                        .unwrap_or(false);
                    audio_renditions.push(AudioRendition {
                        group_id,
                        is_default,
                        uri: resolve_relative_url(master_url, uri),
                    });
                }
            }
        } else if let Some(attrs) = line.strip_prefix("#EXT-X-STREAM-INF:") {
            let height = parse_m3u8_attr(attrs, "RESOLUTION")
                .and_then(|r| r.split('x').nth(1))
                .and_then(|h| h.parse::<u32>().ok())
                .unwrap_or(0);
            let fps = parse_m3u8_attr(attrs, "FRAME-RATE")
                .and_then(|f| f.parse::<f64>().ok())
                .filter(|&f| f.is_finite() && f > 0.5 && f <= 240.0);
            let bandwidth = parse_m3u8_attr(attrs, "BANDWIDTH")
                .and_then(|b| b.parse::<u64>().ok())
                .unwrap_or(0);
            let audio_group = parse_m3u8_attr(attrs, "AUDIO")
                .filter(|a| !a.is_empty())
                .map(str::to_string);
            pending = Some((height, fps, bandwidth, audio_group));
        } else if !line.starts_with('#') {
            if let Some((height, fps, bandwidth, audio_group)) = pending.take() {
                variants.push(VariantCandidate {
                    height,
                    fps: fps.or_else(|| infer_fps_from_variant_uri(line)),
                    bandwidth,
                    audio_group,
                    uri: line.to_string(),
                });
            }
        }
    }

    if variants.is_empty() {
        return (master_url.to_string(), None);
    }

    if res == Resolution::AudioOnly {
        if let Some(rendition) = audio_renditions
            .iter()
            .find(|a| a.is_default)
            .or_else(|| audio_renditions.first())
        {
            return (rendition.uri.clone(), None);
        }
        if let Some(audio) = variants
            .iter()
            .filter(|v| v.height == 0 || v.uri.to_ascii_lowercase().contains("audio"))
            .max_by_key(|v| v.bandwidth)
        {
            return (resolve_relative_url(master_url, &audio.uri), None);
        }
        if let Some(lowest) = variants.iter().min_by_key(|v| (v.height, v.bandwidth)) {
            return (resolve_relative_url(master_url, &lowest.uri), None);
        }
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

    fn pick_best<'a>(items: Vec<&'a VariantCandidate>) -> Option<&'a VariantCandidate> {
        items.into_iter().max_by_key(|v| {
            (
                v.height,
                v.fps.map(|f| (f * 100.0) as u64).unwrap_or(0),
                v.bandwidth,
            )
        })
    }

    let filtered: Vec<&VariantCandidate> = variants
        .iter()
        .filter(|v| {
            let h_ok = max_h.map(|mh| v.height == 0 || v.height <= mh).unwrap_or(true);
            let f_ok = match (max_fps, v.fps) {
                (Some(mf), Some(vf)) => vf <= mf,
                _ => true,
            };
            h_ok && f_ok
        })
        .collect();

    if let Some(chosen) = pick_best(filtered).or_else(|| pick_best(variants.iter().collect())) {
        let video_url = resolve_relative_url(master_url, &chosen.uri);
        let audio_url = if let Some(ref group) = chosen.audio_group {
            audio_renditions
                .iter()
                .find(|a| a.group_id == *group && a.is_default)
                .or_else(|| audio_renditions.iter().find(|a| a.group_id == *group))
                .map(|a| a.uri.clone())
        } else {
            None
        };
        (video_url, audio_url)
    } else {
        (master_url.to_string(), None)
    }
}

fn wait_if_paused(pause_flag: &AtomicBool, cancel_flag: &AtomicBool) -> Result<(), String> {
    while pause_flag.load(Ordering::SeqCst) {
        if cancel_flag.load(Ordering::SeqCst) {
            return Err("Canceled by user".to_string());
        }
        thread::sleep(Duration::from_millis(120));
    }
    if cancel_flag.load(Ordering::SeqCst) {
        return Err("Canceled by user".to_string());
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
    let client = shared_http_client()?;
    on_log(&format!("[download] Direct stream download: {}", url));
    let mut resp = client
        .get(url)
        .header("Origin", "https://kick.com")
        .header("Referer", "https://kick.com/")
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
    let mut last_report = Instant::now();

    loop {
        if let Err(e) = wait_if_paused(pause_flag, cancel_flag) {
            drop(file);
            let _ = fs::remove_file(output_path);
            return Err(e);
        }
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
            let elapsed = start_time.elapsed().as_secs_f64().max(0.1);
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
    if media_text.contains("#EXT-X-KEY:") && !media_text.contains("METHOD=NONE") {
        return Err("Encrypted HLS streams (#EXT-X-KEY) are not supported".to_string());
    }

    let mut init_map_url: Option<String> = None;
    let mut segments: Vec<MediaSegment> = Vec::new();
    let mut elapsed_secs = 0.0_f64;
    let mut pending_dur: Option<f64> = None;

    for raw_line in media_text.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        if let Some(attrs) = line.strip_prefix("#EXT-X-MAP:") {
            if let Some(uri) = parse_m3u8_attr(attrs, "URI") {
                init_map_url = Some(resolve_relative_url(media_url, uri));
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
            });
            elapsed_secs += dur;
        }
    }

    if segments.is_empty() {
        return Err(format!("HLS {} playlist contains no media segments", label));
    }

    let selected: Vec<&MediaSegment> = segments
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
        segments.len(),
        selected.iter().map(|s| s.duration_secs).sum::<f64>()
    ));

    let client = shared_http_client()?;
    let mut out_file =
        File::create(output_path).map_err(|e| format!("Cannot create output file: {}", e))?;
    let mut total_bytes: u64 = 0;

    if let Some(map_url) = init_map_url {
        wait_if_paused(pause_flag, cancel_flag).inspect_err(|_| {
            let _ = fs::remove_file(output_path);
        })?;
        let resp = client
            .get(&map_url)
            .header("Origin", "https://kick.com")
            .header("Referer", "https://kick.com/")
            .send()
            .map_err(|e| format!("Failed to fetch init segment: {}", e))?;
        if resp.status().is_success() {
            let bytes = resp
                .bytes()
                .map_err(|e| format!("Failed reading init segment: {}", e))?;
            out_file
                .write_all(&bytes)
                .map_err(|e| format!("Write error: {}", e))?;
            total_bytes += bytes.len() as u64;
        }
    }

    let total_segs = selected.len();
    let start_time = Instant::now();
    let mut last_report = Instant::now();

    for (idx, seg) in selected.iter().enumerate() {
        if let Err(e) = wait_if_paused(pause_flag, cancel_flag) {
            drop(out_file);
            let _ = fs::remove_file(output_path);
            return Err(e);
        }

        let mut last_err = String::new();
        let mut seg_bytes = None;
        for attempt in 0..3 {
            if cancel_flag.load(Ordering::SeqCst) {
                drop(out_file);
                let _ = fs::remove_file(output_path);
                return Err("Canceled by user".to_string());
            }
            match client
                .get(&seg.url)
                .header("Origin", "https://kick.com")
                .header("Referer", "https://kick.com/")
                .send()
            {
                Ok(resp) if resp.status().is_success() => match resp.bytes() {
                    Ok(b) => {
                        seg_bytes = Some(b);
                        break;
                    }
                    Err(e) => last_err = format!("Read error: {}", e),
                },
                Ok(resp) => last_err = format!("HTTP {}", resp.status().as_u16()),
                Err(e) => last_err = format!("Request error: {}", e),
            }
            if attempt < 2 {
                thread::sleep(Duration::from_millis(300 * (attempt as u64 + 1)));
            }
        }

        let Some(bytes) = seg_bytes else {
            drop(out_file);
            let _ = fs::remove_file(output_path);
            return Err(format!("Segment {} failed: {}", idx + 1, last_err));
        };

        out_file
            .write_all(&bytes)
            .map_err(|e| format!("Disk write error: {}", e))?;
        total_bytes += bytes.len() as u64;

        let done = idx + 1;
        if done == total_segs || last_report.elapsed() >= Duration::from_millis(180) {
            let local_pct = (done as f32 / total_segs as f32).clamp(0.0, 1.0);
            let overall_pct = (progress_base + local_pct * progress_span).clamp(0.0, 1.0);
            let elapsed = start_time.elapsed().as_secs_f64().max(0.1);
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
}
