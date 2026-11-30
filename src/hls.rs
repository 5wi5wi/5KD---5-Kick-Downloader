use crate::config::Resolution;
use crate::extract::{curl_fetch_text, encode_uri_component, shared_http_client, VIDDASTRAGE_PROXY};
use crate::model::{HlsSegmentEntry, StreamVariantMeta};
use crate::probe::StreamProbeInfo;

pub fn resolve_relative_url(base_url: &str, relative: &str) -> String {
    let rel = relative.trim();
    if rel.starts_with("http://") || rel.starts_with("https://") {
        return rel.to_string();
    }
    let base_no_q = base_url.split(&['?', '#'][..]).next().unwrap_or(base_url);
    if rel.starts_with('/') {
        if let Some(scheme_pos) = base_no_q.find("://") {
            let after_scheme = &base_no_q[scheme_pos + 3..];
            let host_end = after_scheme.find('/').unwrap_or(after_scheme.len());
            let origin = &base_no_q[..scheme_pos + 3 + host_end];
            return format!("{}{}", origin, rel);
        }
    }
    if let Some(slash) = base_no_q.rfind('/') {
        format!("{}{}", &base_no_q[..=slash], rel)
    } else {
        rel.to_string()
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
    let needle = format!("{}=", key);
    let mut search = attrs;
    while let Some(pos) = search.find(&needle) {
        let boundary_ok = pos == 0 || matches!(search.as_bytes()[pos - 1], b',' | b' ' | b':');
        let rest = &search[pos + needle.len()..];
        if boundary_ok {
            if let Some(stripped) = rest.strip_prefix('"') {
                let end = stripped.find('"').unwrap_or(stripped.len());
                return Some(&stripped[..end]);
            }
            let end = rest.find(',').unwrap_or(rest.len());
            return Some(rest[..end].trim());
        }
        search = rest;
    }
    None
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
        struct Variant {
            height: u32,
            fps: Option<f64>,
            bandwidth: u64,
            uri: String,
        }
        let mut variants: Vec<Variant> = Vec::new();
        let mut pending: Option<(u32, Option<f64>, u64)> = None;

        for raw_line in master_text.lines() {
            let line = raw_line.trim();
            if line.is_empty() {
                continue;
            }
            if let Some(attrs) = line.strip_prefix("#EXT-X-STREAM-INF:") {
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
                pending = Some((height, fps, bandwidth));
            } else if !line.starts_with('#') {
                if let Some((height, fps, bandwidth)) = pending.take() {
                    variants.push(Variant {
                        height,
                        fps: fps.or_else(|| infer_fps_from_variant_uri(line)),
                        bandwidth,
                        uri: line.to_string(),
                    });
                }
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

        fn pick_best<'a>(items: impl Iterator<Item = &'a Variant>) -> Option<&'a Variant> {
            items.max_by_key(|v| {
                (
                    v.height,
                    v.fps.map(|f| (f * 100.0) as u64).unwrap_or(0),
                    v.bandwidth,
                )
            })
        }

        let filtered = variants.iter().filter(|v| {
            let h_ok = max_h.map(|mh| v.height == 0 || v.height <= mh).unwrap_or(true);
            let f_ok = match (max_fps, v.fps) {
                (Some(mf), Some(vf)) => vf <= mf,
                _ => true,
            };
            h_ok && f_ok
        });

        let chosen = pick_best(filtered).or_else(|| pick_best(variants.iter()));
        if let Some(variant) = chosen {
            info.fps = variant.fps;
            let media_url = resolve_relative_url(m3u8_url, &variant.uri);
            fetch_text_with_kick_headers(&media_url).unwrap_or_default()
        } else {
            String::new()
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

    let mut preview_candidate: Option<(u32, u64, String)> = None;
    let mut first_variant_uri: Option<String> = None;

    if master_text.contains("#EXT-X-STREAM-INF:") {
        let mut pending: Option<(u32, Option<f64>, u64)> = None;
        for raw_line in master_text.lines() {
            let line = raw_line.trim();
            if line.is_empty() {
                continue;
            }
            if let Some(attrs) = line.strip_prefix("#EXT-X-STREAM-INF:") {
                let height = parse_m3u8_attr(attrs, "RESOLUTION")
                    .and_then(|r| r.split('x').nth(1))
                    .and_then(|h| h.parse::<u32>().ok())
                    .unwrap_or(0);
                let fps = parse_m3u8_attr(attrs, "FRAME-RATE")
                    .and_then(|f| f.parse::<f64>().ok())
                    .filter(|&f| f.is_finite() && f > 0.5 && f <= 240.0);
                let bandwidth_bps = parse_m3u8_attr(attrs, "BANDWIDTH")
                    .and_then(|b| b.parse::<u64>().ok())
                    .unwrap_or(0);
                pending = Some((height, fps, bandwidth_bps));
            } else if !line.starts_with('#') {
                if let Some((height, fps_attr, bandwidth_bps)) = pending.take() {
                    if first_variant_uri.is_none() {
                        first_variant_uri = Some(line.to_string());
                    }
                    // Pick the lowest-resolution / lowest-bandwidth video variant for ultra-fast scrubbing previews
                    let sort_h = if height > 0 { height } else { u32::MAX };
                    let sort_bw = if bandwidth_bps > 0 {
                        bandwidth_bps
                    } else {
                        u64::MAX
                    };
                    let is_better_preview = match &preview_candidate {
                        None => true,
                        Some((best_h, best_bw, _)) => (sort_h, sort_bw) < (*best_h, *best_bw),
                    };
                    if is_better_preview {
                        preview_candidate = Some((sort_h, sort_bw, line.to_string()));
                    }

                    let fps = fps_attr.or_else(|| infer_fps_from_variant_uri(line));
                    let label = if height > 0 {
                        if let Some(f) = fps.filter(|&f| f >= 48.0) {
                            format!("{}p{}", height, f.round() as u32)
                        } else {
                            format!("{}p", height)
                        }
                    } else if bandwidth_bps > 0 {
                        "Source".to_string()
                    } else {
                        continue;
                    };
                    if let Some(existing) = result.variants.iter_mut().find(|v| v.label == label) {
                        if bandwidth_bps > existing.bandwidth_bps {
                            existing.bandwidth_bps = bandwidth_bps;
                        }
                    } else {
                        result.variants.push(StreamVariantMeta {
                            label,
                            height,
                            fps,
                            bandwidth_bps,
                        });
                    }
                }
            }
        }
        result.variants.sort_by(|a, b| {
            b.height
                .cmp(&a.height)
                .then_with(|| {
                    b.fps
                        .map(|f| (f * 100.0) as u64)
                        .unwrap_or(0)
                        .cmp(&a.fps.map(|f| (f * 100.0) as u64).unwrap_or(0))
                })
                .then_with(|| b.bandwidth_bps.cmp(&a.bandwidth_bps))
        });
    }

    let chosen_uri = preview_candidate
        .map(|(_, _, u)| u)
        .or(first_variant_uri);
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
}
