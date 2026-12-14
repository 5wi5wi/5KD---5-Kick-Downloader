use crate::config::Resolution;
use crate::extract::{curl_fetch_text, encode_uri_component, shared_http_client, VIDDASTRAGE_PROXY};
use crate::model::{HlsSegmentEntry, StreamVariantMeta};
use crate::probe::StreamProbeInfo;

pub fn resolve_relative_url(base_url: &str, relative: &str) -> String {
    let rel = relative.trim();
    match reqwest::Url::parse(base_url) {
        Ok(base) => base
            .join(rel)
            .map(|url| url.to_string())
            .unwrap_or_else(|_| rel.to_string()),
        Err(_) => rel.to_string(),
    }
}

/// Fetches HLS playlist text: tries direct reqwest first, then direct curl, and only
/// falls back to the CORS proxy as a last resort.
pub fn fetch_text_with_kick_headers(url: &str) -> Option<String> {
    if let Ok(client) = shared_http_client() {
        if let Ok(resp) = client
            .get(url)
            .header("Origin", "https://kick.com")
            .header("Referer", "https://kick.com/")
            .send()
        {
            if resp.status().is_success() {
                if let Ok(body) = resp.text() {
                    if !body.trim().is_empty() {
                        return Some(body);
                    }
                }
            }
        }
    }
    if let Some(body) = curl_fetch_text(url) {
        return Some(body);
    }
    if let Ok(client) = shared_http_client() {
        let proxied = format!("{}{}", VIDDASTRAGE_PROXY, encode_uri_component(url));
        if let Ok(resp) = client.get(&proxied).send() {
            if resp.status().is_success() {
                if let Ok(body) = resp.text() {
                    if !body.trim().is_empty() {
                        return Some(body);
                    }
                }
            }
        }
    }
    None
}

pub fn parse_m3u8_attr<'a>(attrs: &'a str, key: &str) -> Option<&'a str> {
    let mut start = 0usize;
    let mut in_quotes = false;
    for (idx, &byte) in attrs.as_bytes().iter().enumerate() {
        match byte {
            b'"' => in_quotes = !in_quotes,
            b',' if !in_quotes => {
                if let Some(value) = attr_in_token(&attrs[start..idx], key) {
                    return Some(value);
                }
                start = idx + 1;
            }
            _ => {}
        }
    }
    attr_in_token(&attrs[start..], key)
}

/// Matches one `KEY=VALUE` token; quoted values are returned unquoted.
fn attr_in_token<'a>(token: &'a str, key: &str) -> Option<&'a str> {
    let (name, value) = token.split_once('=')?;
    if name.trim() != key {
        return None;
    }
    let value = value.trim_start();
    match value.strip_prefix('"') {
        Some(rest) => Some(&rest[..rest.find('"').unwrap_or(rest.len())]),
        None => Some(value.trim()),
    }
}

#[derive(Debug, Clone, Default)]
pub struct MasterVariant {
    pub height: u32,
    pub fps: Option<f64>,
    pub bandwidth: u64,
    pub audio_group: Option<String>,
    pub uri: String,
}

#[derive(Debug, Clone, Default)]
pub struct AudioRendition {
    pub group_id: String,
    pub is_default: bool,
    pub uri: String,
}

#[derive(Debug, Default)]
pub struct MasterPlaylist {
    pub variants: Vec<MasterVariant>,
    pub audio: Vec<AudioRendition>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SelectedMedia {
    pub uri: String,
    pub fps: Option<f64>,
    pub audio_uri: Option<String>,
}

/// Parses `#EXT-X-STREAM-INF:` variants and `#EXT-X-MEDIA:TYPE=AUDIO` renditions.
/// URIs stay relative to the master playlist URL.
pub fn parse_master_playlist(master_text: &str) -> MasterPlaylist {
    let mut playlist = MasterPlaylist::default();
    let mut pending: Option<(u32, Option<f64>, u64, Option<String>)> = None;

    for raw_line in master_text.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        if let Some(attrs) = line.strip_prefix("#EXT-X-MEDIA:") {
            let is_audio = parse_m3u8_attr(attrs, "TYPE")
                .map(|t| t.eq_ignore_ascii_case("AUDIO"))
                .unwrap_or(false);
            if is_audio {
                if let Some(uri) = parse_m3u8_attr(attrs, "URI").filter(|u| !u.is_empty()) {
                    playlist.audio.push(AudioRendition {
                        group_id: parse_m3u8_attr(attrs, "GROUP-ID")
                            .unwrap_or("")
                            .to_string(),
                        is_default: parse_m3u8_attr(attrs, "DEFAULT")
                            .map(|d| d.eq_ignore_ascii_case("YES"))
                            .unwrap_or(false),
                        uri: uri.to_string(),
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
                playlist.variants.push(MasterVariant {
                    height,
                    fps: fps.or_else(|| infer_fps_from_variant_uri(line)),
                    bandwidth,
                    audio_group,
                    uri: line.to_string(),
                });
            }
        }
    }
    playlist
}

fn resolution_limits(res: Resolution) -> (Option<u32>, Option<f64>) {
    match res {
        Resolution::R1080p60 => (Some(1080), Some(60.5)),
        Resolution::R1080p => (Some(1080), None),
        Resolution::R720p60 => (Some(720), Some(60.5)),
        Resolution::R720p => (Some(720), None),
        Resolution::R480p => (Some(480), None),
        Resolution::R360p => (Some(360), None),
        Resolution::AudioOnly => (None, None),
    }
}

fn fps_rank(fps: Option<f64>) -> u64 {
    fps.map(|f| (f * 100.0) as u64).unwrap_or(0)
}

fn pick_best_variant<'a>(
    items: impl Iterator<Item = &'a MasterVariant>,
) -> Option<&'a MasterVariant> {
    items.max_by_key(|v| (v.height, fps_rank(v.fps), v.bandwidth))
}

/// Single owner of variant/audio selection rules for both probing and downloading.
pub fn select_media(playlist: &MasterPlaylist, res: Resolution) -> Option<SelectedMedia> {
    if res == Resolution::AudioOnly {
        if let Some(rendition) = playlist
            .audio
            .iter()
            .find(|a| a.is_default)
            .or_else(|| playlist.audio.first())
        {
            return Some(SelectedMedia {
                uri: rendition.uri.clone(),
                fps: None,
                audio_uri: None,
            });
        }
        if let Some(audio) = playlist
            .variants
            .iter()
            .filter(|v| v.height == 0 || v.uri.to_ascii_lowercase().contains("audio"))
            .max_by_key(|v| v.bandwidth)
        {
            return Some(SelectedMedia {
                uri: audio.uri.clone(),
                fps: audio.fps,
                audio_uri: None,
            });
        }
        return playlist
            .variants
            .iter()
            .min_by_key(|v| (v.height, v.bandwidth))
            .map(|v| SelectedMedia {
                uri: v.uri.clone(),
                fps: v.fps,
                audio_uri: None,
            });
    }

    let (max_h, max_fps) = resolution_limits(res);
    let filtered = playlist.variants.iter().filter(|v| {
        let h_ok = max_h.map(|mh| v.height == 0 || v.height <= mh).unwrap_or(true);
        let f_ok = match (max_fps, v.fps) {
            (Some(mf), Some(vf)) => vf <= mf,
            _ => true,
        };
        h_ok && f_ok
    });

    let chosen = pick_best_variant(filtered).or_else(|| pick_best_variant(playlist.variants.iter()))?;
    let audio_uri = chosen.audio_group.as_ref().and_then(|group| {
        playlist
            .audio
            .iter()
            .find(|a| a.group_id == *group && a.is_default)
            .or_else(|| playlist.audio.iter().find(|a| a.group_id == *group))
            .map(|a| a.uri.clone())
    });
    Some(SelectedMedia {
        uri: chosen.uri.clone(),
        fps: chosen.fps,
        audio_uri,
    })
}

fn variant_label(height: u32, fps: Option<f64>, bandwidth: u64) -> Option<String> {
    if height > 0 {
        Some(match fps.filter(|&f| f >= 48.0) {
            Some(f) => format!("{}p{}", height, f.round() as u32),
            None => format!("{}p", height),
        })
    } else if bandwidth > 0 {
        Some("Source".to_string())
    } else {
        None
    }
}

pub fn infer_fps_from_variant_uri(uri: &str) -> Option<f64> {
    let lower = uri.to_ascii_lowercase();
    if lower.contains("p60") || lower.contains("60fps") {
        Some(60.0)
    } else if lower.contains("p50") || lower.contains("50fps") {
        Some(50.0)
    } else if lower.contains("p30") || lower.contains("30fps") {
        Some(30.0)
    } else {
        None
    }
}

pub fn probe_hls_stream(m3u8_url: &str, res: Resolution) -> StreamProbeInfo {
    let mut info = StreamProbeInfo::default();
    let Some(master_text) = fetch_text_with_kick_headers(m3u8_url) else {
        return info;
    };
    if !master_text.contains("#EXTM3U") {
        return info;
    }

    let media_text = if master_text.contains("#EXT-X-STREAM-INF:") {
        match select_media(&parse_master_playlist(&master_text), res) {
            Some(selected) => {
                info.fps = selected.fps;
                let media_url = resolve_relative_url(m3u8_url, &selected.uri);
                fetch_text_with_kick_headers(&media_url).unwrap_or_default()
            }
            None => String::new(),
        }
    } else {
        info.fps = infer_fps_from_variant_uri(m3u8_url);
        master_text
    };

    let mut total_dur = 0.0_f64;
    let mut seg_count = 0u64;
    for line in media_text.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("#EXTINF:") {
            let num_part = rest.split(',').next().unwrap_or("").trim();
            if let Ok(sec) = num_part.parse::<f64>() {
                if sec.is_finite() && sec > 0.0 {
                    total_dur += sec;
                    seg_count += 1;
                }
            }
        }
    }

    if seg_count > 0 && total_dur > 0.0 {
        info.duration_secs = Some(total_dur);
    }
    info
}

pub struct HlsPreviewProbe {
    pub variants: Vec<StreamVariantMeta>,
    pub duration_secs: Option<f64>,
    pub preview_stream_url: Option<String>,
    pub preview_segments: Vec<HlsSegmentEntry>,
}

pub fn probe_hls_variants_for_preview(m3u8_url: &str) -> HlsPreviewProbe {
    let mut result = HlsPreviewProbe {
        variants: Vec::new(),
        duration_secs: None,
        preview_stream_url: None,
        preview_segments: Vec::new(),
    };
    if !m3u8_url.to_ascii_lowercase().contains(".m3u8") {
        return result;
    }
    let Some(master_text) = fetch_text_with_kick_headers(m3u8_url) else {
        return result;
    };
    if !master_text.contains("#EXTM3U") {
        return result;
    }

    let mut chosen_uri: Option<String> = None;

    if master_text.contains("#EXT-X-STREAM-INF:") {
        let playlist = parse_master_playlist(&master_text);
        let mut preview_candidate: Option<(u32, u64)> = None;
        for variant in &playlist.variants {
            // Lowest-resolution / lowest-bandwidth variant keeps scrubbing previews fast.
            let sort_h = if variant.height > 0 {
                variant.height
            } else {
                u32::MAX
            };
            let sort_bw = if variant.bandwidth > 0 {
                variant.bandwidth
            } else {
                u64::MAX
            };
            let is_better_preview = match preview_candidate {
                None => true,
                Some((best_h, best_bw)) => (sort_h, sort_bw) < (best_h, best_bw),
            };
            if is_better_preview {
                preview_candidate = Some((sort_h, sort_bw));
                chosen_uri = Some(variant.uri.clone());
            }

            let Some(label) = variant_label(variant.height, variant.fps, variant.bandwidth) else {
                continue;
            };
            if let Some(existing) = result.variants.iter_mut().find(|v| v.label == label) {
                if variant.bandwidth > existing.bandwidth_bps {
                    existing.bandwidth_bps = variant.bandwidth;
                }
            } else {
                result.variants.push(StreamVariantMeta {
                    label,
                    height: variant.height,
                    fps: variant.fps,
                    bandwidth_bps: variant.bandwidth,
                });
            }
        }
        result.variants.sort_by(|a, b| {
            b.height
                .cmp(&a.height)
                .then_with(|| fps_rank(b.fps).cmp(&fps_rank(a.fps)))
                .then_with(|| b.bandwidth_bps.cmp(&a.bandwidth_bps))
        });
    }

    let (media_base_url, media_text) = if let Some(uri) = chosen_uri {
        let resolved = resolve_relative_url(m3u8_url, &uri);
        result.preview_stream_url = Some(resolved.clone());
        let txt = fetch_text_with_kick_headers(&resolved).unwrap_or_default();
        (resolved, txt)
    } else {
        result.preview_stream_url = Some(m3u8_url.to_string());
        (m3u8_url.to_string(), master_text)
    };

    let has_complex_hls = media_text.contains("#EXT-X-KEY:")
        || media_text.contains("#EXT-X-MAP:")
        || media_text.contains("#EXT-X-BYTERANGE:");

    let mut total_dur = 0.0_f64;
    let mut segs = 0u64;
    let mut pending_seg_dur: Option<f64> = None;
    let mut direct_ts_ok = !has_complex_hls;
    let mut parsed_segments: Vec<HlsSegmentEntry> = Vec::new();

    for raw_line in media_text.lines() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("#EXTINF:") {
            let num_part = rest.split(',').next().unwrap_or("").trim();
            if let Ok(sec) = num_part.parse::<f64>() {
                if sec.is_finite() && sec > 0.0 {
                    pending_seg_dur = Some(sec);
                }
            }
        } else if !trimmed.starts_with('#') {
            if let Some(sec) = pending_seg_dur.take() {
                if direct_ts_ok {
                    let seg_url = resolve_relative_url(&media_base_url, trimmed);
                    let path_part = seg_url.split(&['?', '#'][..]).next().unwrap_or(&seg_url);
                    if path_part.to_ascii_lowercase().ends_with(".ts") {
                        parsed_segments.push(HlsSegmentEntry {
                            start_secs: total_dur,
                            duration_secs: sec,
                            url: seg_url,
                        });
                    } else {
                        direct_ts_ok = false;
                        parsed_segments.clear();
                    }
                }
                total_dur += sec;
                segs += 1;
            }
        }
    }

    if segs > 0 && total_dur > 0.0 {
        result.duration_secs = Some(total_dur);
    }
    if direct_ts_ok && !parsed_segments.is_empty() {
        result.preview_segments = parsed_segments;
    }

    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_relative_url_handles_absolute_root_and_relative_paths() {
        let base = "https://stream.kick.com/ivs/v1/abc/media/hls/master.m3u8?token=1";
        assert_eq!(
            resolve_relative_url(base, "https://other.cdn/seg.ts"),
            "https://other.cdn/seg.ts"
        );
        assert_eq!(
            resolve_relative_url(base, "/root/playlist.m3u8"),
            "https://stream.kick.com/root/playlist.m3u8"
        );
        assert_eq!(
            resolve_relative_url(base, "1080p60/playlist.m3u8"),
            "https://stream.kick.com/ivs/v1/abc/media/hls/1080p60/playlist.m3u8"
        );
        assert_eq!(
            resolve_relative_url(base, "//cdn.example.com/seg.ts"),
            "https://cdn.example.com/seg.ts"
        );
        assert_eq!(
            resolve_relative_url(base, "../other/seg.ts"),
            "https://stream.kick.com/ivs/v1/abc/media/other/seg.ts"
        );
        assert_eq!(
            resolve_relative_url(base, "seg.ts?token=2"),
            "https://stream.kick.com/ivs/v1/abc/media/hls/seg.ts?token=2"
        );
    }

    #[test]
    fn parse_m3u8_attr_respects_boundaries_and_quotes() {
        let attrs =
            r#"AVERAGE-BANDWIDTH=5000000,BANDWIDTH=6000000,RESOLUTION=1920x1080,CODECS="avc1.64002a,mp4a.40.2",FRAME-RATE=60.000"#;
        assert_eq!(parse_m3u8_attr(attrs, "BANDWIDTH"), Some("6000000"));
        assert_eq!(parse_m3u8_attr(attrs, "RESOLUTION"), Some("1920x1080"));
        assert_eq!(
            parse_m3u8_attr(attrs, "CODECS"),
            Some("avc1.64002a,mp4a.40.2")
        );
        assert_eq!(parse_m3u8_attr(attrs, "FRAME-RATE"), Some("60.000"));
    }

    #[test]
    fn parse_m3u8_attr_ignores_keys_inside_quoted_values() {
        let attrs = r#"CODECS="BANDWIDTH=1,RESOLUTION=1x1",BANDWIDTH=6000000"#;
        assert_eq!(parse_m3u8_attr(attrs, "BANDWIDTH"), Some("6000000"));
        assert_eq!(parse_m3u8_attr(attrs, "RESOLUTION"), None);
        let key_attrs = r#"METHOD=NONE,URI="https://cdn.test/key.bin?METHOD=AES-128""#;
        assert_eq!(parse_m3u8_attr(key_attrs, "METHOD"), Some("NONE"));
    }

    #[test]
    fn master_playlist_selection_is_shared() {
        let master = "#EXTM3U\n\
            #EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"aud\",NAME=\"en\",DEFAULT=YES,URI=\"audio/en.m3u8\"\n\
            #EXT-X-STREAM-INF:BANDWIDTH=6000000,RESOLUTION=1920x1080,FRAME-RATE=60.000,AUDIO=\"aud\"\n\
            1080p60/playlist.m3u8\n\
            #EXT-X-STREAM-INF:BANDWIDTH=900000,RESOLUTION=640x360\n\
            360p30/playlist.m3u8\n";
        let playlist = parse_master_playlist(master);
        assert_eq!(playlist.variants.len(), 2);
        assert_eq!(playlist.audio.len(), 1);

        let hd = select_media(&playlist, Resolution::R1080p60).unwrap();
        assert_eq!(hd.uri, "1080p60/playlist.m3u8");
        assert_eq!(hd.fps, Some(60.0));
        assert_eq!(hd.audio_uri.as_deref(), Some("audio/en.m3u8"));

        let sd = select_media(&playlist, Resolution::R720p).unwrap();
        assert_eq!(sd.uri, "360p30/playlist.m3u8");
        assert_eq!(sd.audio_uri, None);

        let audio = select_media(&playlist, Resolution::AudioOnly).unwrap();
        assert_eq!(audio.uri, "audio/en.m3u8");
    }
}
