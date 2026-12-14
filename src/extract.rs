use serde_json::Value;
#[cfg(target_os = "windows")]
use std::os::windows::process::CommandExt;
use std::path::Path;
#[cfg(not(target_os = "android"))]
use std::process::{Command, Stdio};
use std::sync::mpsc::Sender;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use crate::model::{ExtractedVodMeta, WorkerEvent, CHROME_UA};
use crate::deps::{self, Tool};
#[cfg(target_os = "windows")]
use crate::process::CREATE_NO_WINDOW;

const AWS_ID: &str = "196233775518";
pub const VIDDASTRAGE_PROXY: &str = "https://cors.viddastrage.workers.dev/corsproxy/?apiurl=";
const CORS_LOL_PROXY: &str = "https://api.cors.lol/?url=";
const PREFIXES_URL: &str =
    "https://raw.githubusercontent.com/mortyobnoxious/kickvod-extractor/refs/heads/main/prefixes.json";

/// Shared connection-pooled HTTP client initialized once on first extraction.
pub fn shared_http_client() -> Result<&'static reqwest::blocking::Client, String> {
    static CLIENT: OnceLock<Result<reqwest::blocking::Client, String>> = OnceLock::new();
    CLIENT
        .get_or_init(|| {
            reqwest::blocking::Client::builder()
                .user_agent(CHROME_UA)
                .timeout(Duration::from_secs(12))
                .pool_max_idle_per_host(4)
                .build()
                .map_err(|e| e.to_string())
        })
        .as_ref()
        .map_err(|e| e.clone())
}

pub fn encode_uri_component(s: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = String::with_capacity(s.len() + 32);
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char);
            }
            _ => {
                out.push('%');
                out.push(HEX[(b >> 4) as usize] as char);
                out.push(HEX[(b & 0x0F) as usize] as char);
            }
        }
    }
    out
}

fn is_valid_kick_payload(val: &Value) -> bool {
    match val {
        Value::Array(_) => true,
        Value::Object(map) => {
            if map.contains_key("error") {
                return false;
            }
            if let Some(msg) = map.get("message").and_then(|m| m.as_str()) {
                if msg.contains("No query results") || msg.contains("Not Found") {
                    return false;
                }
            }
            true
        }
        _ => false,
    }
}

/// Validates that a stream URL returned via an untrusted third-party proxy points to a
/// known Kick / AWS IVS / CloudFront media host over HTTPS.
pub fn is_trusted_kick_stream_url(url: &str) -> bool {
    let trimmed = url.trim();
    let Some(rest) = trimmed.strip_prefix("https://") else {
        return false;
    };
    let authority = rest.split(&['/', '?', '#'][..]).next().unwrap_or("");
    if authority.is_empty() || authority.contains('@') {
        return false;
    }
    let host = authority
        .split(':')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    host == "kick.com"
        || host.ends_with(".kick.com")
        || host.ends_with(".live-video.net")
        || host.ends_with(".cloudfront.net")
        || host.ends_with(".amazonaws.com")
}

#[cfg(not(target_os = "android"))]
pub fn curl_fetch_text(url: &str) -> Option<String> {
    let mut cmd = Command::new("curl");
    cmd.args([
        "-sS",
        "-L",
        "--max-time",
        "12",
        "-H",
        "Accept: application/json",
        "-A",
        CHROME_UA,
        "--",
        url,
    ])
    .stdin(Stdio::null())
    .stdout(Stdio::piped())
    .stderr(Stdio::null());

    #[cfg(target_os = "windows")]
    cmd.creation_flags(CREATE_NO_WINDOW);

    let out = cmd.output().ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if text.is_empty() {
        None
    } else {
        Some(text)
    }
}

#[cfg(target_os = "android")]
pub fn curl_fetch_text(url: &str) -> Option<String> {
    crate::jni_bridge::android_http_fetch_text(url)
}

/// Why a direct HTTP JSON fetch failed. `NotFound` is definitive (retrying via curl or
/// third-party proxies cannot succeed); everything else may still work through a fallback.
enum JsonFetchFailure {
    NotFound,
    Retry,
}

fn fetch_json_via_reqwest(
    client: &reqwest::blocking::Client,
    url: &str,
    label: &str,
    errors: &mut Vec<String>,
) -> Result<Value, JsonFetchFailure> {
    match client
        .get(url)
        .header("Accept", "application/json")
        .send()
    {
        Ok(resp) => {
            let status = resp.status();
            if status == reqwest::StatusCode::NOT_FOUND {
                errors.push(format!("{}: HTTP 404", label));
                return Err(JsonFetchFailure::NotFound);
            }
            if status.is_success() {
                match resp.text() {
                    Ok(body) => match serde_json::from_str::<Value>(&body) {
                        Ok(val) => {
                            if is_valid_kick_payload(&val) {
                                return Ok(val);
                            }
                            errors.push(format!("{}: API error payload", label));
                        }
                        Err(_) => {
                            errors.push(format!("{}: non-JSON response", label));
                        }
                    },
                    Err(e) => {
                        errors.push(format!("{}: read error ({})", label, e));
                    }
                }
            } else {
                errors.push(format!("{}: HTTP {}", label, status.as_u16()));
            }
        }
        Err(e) => {
            errors.push(format!("{}: {}", label, e));
        }
    }
    Err(JsonFetchFailure::Retry)
}

/// Fetches JSON from Kick's API: tries direct reqwest first, then direct curl, and only
/// falls back to third-party CORS proxies as a last resort.
/// Returns `(payload, used_proxy)`.
pub(crate) fn get_kick_json(
    client: &reqwest::blocking::Client,
    target_url: &str,
    tx: Option<&Sender<WorkerEvent>>,
) -> Result<(Value, bool), String> {
    let mut errors: Vec<String> = Vec::with_capacity(4);

    // 1. Direct HTTPS call via reqwest (preferred — no third-party disclosure).
    // A definitive 404 stops here: curl and the CORS proxies would only repeat it.
    match fetch_json_via_reqwest(client, target_url, "direct", &mut errors) {
        Ok(val) => return Ok((val, false)),
        Err(JsonFetchFailure::NotFound) => {
            return Err(format!("HTTP 404 Not Found ({})", target_url));
        }
        Err(JsonFetchFailure::Retry) => {}
    }

    // 2. Direct HTTPS call via native curl (handles Cloudflare/TLS edge filtering directly)
    if let Some(body) = curl_fetch_text(target_url) {
        if let Ok(val) = serde_json::from_str::<Value>(&body) {
            if is_valid_kick_payload(&val) {
                if let Some(sender) = tx {
                    let _ = sender.send(WorkerEvent::Log(
                        "[extractor] Fetched metadata via direct curl".to_string(),
                    ));
                }
                return Ok((val, false));
            }
        }
    }

    // 3. Last-resort fallback to third-party CORS proxies (responses are host-validated)
    let encoded = encode_uri_component(target_url);
    let proxy_candidates = [
        ("viddastrage", format!("{}{}", VIDDASTRAGE_PROXY, encoded)),
        ("cors.lol", format!("{}{}", CORS_LOL_PROXY, encoded)),
    ];

    for (label, candidate) in &proxy_candidates {
        if let Ok(val) = fetch_json_via_reqwest(client, candidate, label, &mut errors) {
            if let Some(sender) = tx {
                let _ = sender.send(WorkerEvent::Log(format!(
                    "[extractor] Direct Kick API blocked; used fallback proxy ({})",
                    label
                )));
            }
            return Ok((val, true));
        }
    }

    for (label, candidate) in &proxy_candidates {
        if let Some(body) = curl_fetch_text(candidate) {
            if let Ok(val) = serde_json::from_str::<Value>(&body) {
                if is_valid_kick_payload(&val) {
                    if let Some(sender) = tx {
                        let _ = sender.send(WorkerEvent::Log(format!(
                            "[extractor] Direct Kick API blocked; used curl fallback proxy ({})",
                            label
                        )));
                    }
                    return Ok((val, true));
                }
            }
        }
    }

    let summary = if errors.is_empty() {
        format!("No response from Kick API ({})", target_url)
    } else {
        errors.join(" | ")
    };
    Err(summary)
}

fn test_m3u8_url(client: &reqwest::blocking::Client, m3u8_url: &str) -> bool {
    // 1. Direct reqwest probe
    if let Ok(resp) = client
        .get(m3u8_url)
        .header("Range", "bytes=0-511")
        .send()
    {
        if resp.status().is_success() {
            if let Ok(body) = resp.text() {
                if body.contains("#EXTM3U") {
                    return true;
                }
            }
        }
    }
    // 2. Direct curl probe
    if let Some(body) = curl_fetch_text(m3u8_url) {
        if body.contains("#EXTM3U") {
            return true;
        }
    }
    // 3. Last-resort proxy HEAD probe
    let proxied = format!("{}{}", VIDDASTRAGE_PROXY, encode_uri_component(m3u8_url));
    if let Ok(resp) = client.head(&proxied).send() {
        if resp.status().is_success() {
            return true;
        }
    }
    false
}

/// Zero-dependency UTC timestamp parser replacing chrono.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ParsedUtc {
    pub year: i32,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
    pub timestamp_ms: i64,
}

impl ParsedUtc {
    pub fn ivs_time_path(self) -> String {
        format!(
            "{}/{}/{}/{}/{}",
            self.year, self.month, self.day, self.hour, self.minute
        )
    }
}

/// Howard Hinnant's civil-to-days algorithm (days since Unix epoch 1970-01-01).
fn days_from_civil(y: i32, m: u32, d: u32) -> i64 {
    let y = y as i64 - if m <= 2 { 1 } else { 0 };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = (y - era * 400) as u32;
    let mp = if m > 2 { m - 3 } else { m + 9 };
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe as i64 - 719468
}

/// Parses Kick UTC strings like "2026-11-13 04:48:06" or "2026-11-13T04:48:07.000000Z".
pub fn parse_kick_utc(s: &str) -> Option<ParsedUtc> {
    let b = s.trim().as_bytes();
    if b.len() < 19 {
        return None;
    }
    if b[4] != b'-' || b[7] != b'-' || (b[10] != b' ' && b[10] != b'T' && b[10] != b't') {
        return None;
    }
    if b[13] != b':' || b[16] != b':' {
        return None;
    }
    let year: i32 = std::str::from_utf8(&b[0..4]).ok()?.parse().ok()?;
    let month: u32 = std::str::from_utf8(&b[5..7]).ok()?.parse().ok()?;
    let day: u32 = std::str::from_utf8(&b[8..10]).ok()?.parse().ok()?;
    let hour: u32 = std::str::from_utf8(&b[11..13]).ok()?.parse().ok()?;
    let minute: u32 = std::str::from_utf8(&b[14..16]).ok()?.parse().ok()?;
    let second: u32 = std::str::from_utf8(&b[17..19]).ok()?.parse().ok()?;

    if !(1..=12).contains(&month)
        || !(1..=31).contains(&day)
        || hour > 23
        || minute > 59
        || second > 60
    {
        return None;
    }

    let days = days_from_civil(year, month, day);
    let secs = days * 86_400 + (hour as i64) * 3_600 + (minute as i64) * 60 + (second as i64);
    Some(ParsedUtc {
        year,
        month,
        day,
        hour,
        minute,
        timestamp_ms: secs * 1000,
    })
}

/// Extracts the 48-bit Unix millisecond timestamp from a UUIDv7 string without allocating.
pub fn uuid_prefix_timestamp_ms(uuid: &str) -> i64 {
    let mut acc: i64 = 0;
    let mut digits = 0usize;
    for b in uuid.bytes() {
        if b == b'-' {
            continue;
        }
        let val = match b {
            b'0'..=b'9' => (b - b'0') as i64,
            b'a'..=b'f' => (b - b'a' + 10) as i64,
            b'A'..=b'F' => (b - b'A' + 10) as i64,
            _ => return 0,
        };
        acc = (acc << 4) | val;
        digits += 1;
        if digits == 12 {
            return acc;
        }
    }
    0
}

/// Finds a Kick VOD manifest in watch-page HTML (`og:video` or JSON-LD `contentUrl`).
fn find_manifest_in_html(html: &str) -> Option<String> {
    const MARKERS: [&str; 3] = [
        "property=\"og:video\" content=\"",
        "property=\"og:video:url\" content=\"",
        "\"contentUrl\":\"",
    ];
    for marker in MARKERS {
        let Some(start) = html.find(marker) else {
            continue;
        };
        let rest = &html[start + marker.len()..];
        let Some(end) = rest.find('"') else {
            continue;
        };
        let url = rest[..end]
            .replace("&amp;", "&")
            .replace("\\/", "/");
        if url.starts_with("https://") && is_trusted_kick_stream_url(&url) {
            return Some(url);
        }
    }
    None
}

fn fetch_watch_page_manifest(
    client: &reqwest::blocking::Client,
    watch_url: &str,
    tx: &Sender<WorkerEvent>,
) -> Option<String> {
    let _ = tx.send(WorkerEvent::Log(
        "[extractor] Reading playback URL from Kick watch page...".to_string(),
    ));
    let body = client
        .get(watch_url)
        .header(
            "Accept",
            "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8",
        )
        .send()
        .ok()
        .filter(|response| response.status().is_success())
        .and_then(|response| response.text().ok())
        .or_else(|| curl_fetch_text(watch_url))?;
    find_manifest_in_html(&body)
}

fn extract_thumb_ids(thumb: &str) -> Option<(&str, &str)> {
    let idx = thumb.find("video_thumbnails/")?;
    let rest = &thumb[idx + "video_thumbnails/".len()..];
    let mut parts = rest.split('/');
    let session = parts.next().filter(|s| !s.is_empty())?;
    let segment = parts.next().filter(|s| !s.is_empty())?;
    Some((session, segment))
}

fn get_cached_prefixes(
    client: &reqwest::blocking::Client,
    tx: &Sender<WorkerEvent>,
) -> Result<&'static [String], String> {
    static CACHED_PREFIXES: OnceLock<Vec<String>> = OnceLock::new();
    if let Some(list) = CACHED_PREFIXES.get() {
        return Ok(list.as_slice());
    }
    let _ = tx.send(WorkerEvent::Log(
        "[extractor] Fetching CDN prefixes list from kickvod-extractor...".to_string(),
    ));
    let (val, _) = get_kick_json(client, PREFIXES_URL, Some(tx))?;
    let mut parsed = Vec::new();
    if let Some(arr) = val.as_array() {
        parsed.reserve(arr.len());
        for item in arr {
            if let Some(s) = item.as_str() {
                parsed.push(s.to_string());
            }
        }
    }
    // Only cache a non-empty list; a transient bad response must not poison every later VOD.
    if !parsed.is_empty() {
        let _ = CACHED_PREFIXES.set(parsed);
    }
    Ok(CACHED_PREFIXES.get().map(|v| v.as_slice()).unwrap_or(&[]))
}

/// Sanitizes a VOD or Clip title into a safe cross-platform filename stem.
pub fn sanitize_filename(raw_title: &str, fallback: &str) -> String {
    let mut cleaned = String::with_capacity(raw_title.len());
    let mut last_was_space = false;

    for ch in raw_title.chars() {
        if ch.is_control()
            || ch.is_whitespace()
            || matches!(ch, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
        {
            if !last_was_space && !cleaned.is_empty() {
                cleaned.push(' ');
                last_was_space = true;
            }
        } else {
            cleaned.push(ch);
            last_was_space = false;
        }
    }

    let trimmed = cleaned.trim_matches(|c: char| c.is_whitespace() || c == '.');
    let chosen = if trimmed.is_empty() {
        fallback.trim_matches(|c: char| c.is_whitespace() || c == '.')
    } else {
        trimmed
    };

    let mut final_stem: String = chosen.chars().take(150).collect();
    while final_stem.ends_with('.') || final_stem.ends_with(' ') {
        final_stem.pop();
    }

    // Guard against reserved Windows device filenames
    let upper = final_stem.to_ascii_uppercase();
    if matches!(
        upper.as_str(),
        "" | "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    ) {
        return "Kick_VOD".to_string();
    }

    final_stem
}

/// Builds the full output file path using the VOD/Clip title and disambiguates if the file already exists.
pub fn build_output_filepath(
    output_dir: &str,
    session_title: &str,
    channel_slug: &str,
    ext_str: &str,
) -> String {
    let trimmed_dir = output_dir.trim();
    let lower_dir = trimmed_dir.to_ascii_lowercase();
    if lower_dir.ends_with(".mkv") || lower_dir.ends_with(".mp4") || lower_dir.ends_with(".ts") {
        return trimmed_dir.to_string();
    }

    let fallback_name = if channel_slug.is_empty() {
        "Kick_VOD".to_string()
    } else {
        format!("{}_VOD", channel_slug)
    };
    let stem = sanitize_filename(session_title, &fallback_name);
    let base_dir = Path::new(trimmed_dir);

    let first_candidate = base_dir.join(format!("{}.{}", stem, ext_str));
    if !first_candidate.exists() {
        return first_candidate.display().to_string();
    }

    for idx in 1..1000 {
        let candidate = base_dir.join(format!("{} ({}).{}", stem, idx, ext_str));
        if !candidate.exists() {
            return candidate.display().to_string();
        }
    }

    first_candidate.display().to_string()
}

pub fn non_empty_str(val: Option<&Value>) -> Option<&str> {
    val.and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

fn format_kick_date(raw: &str) -> Option<String> {
    let s = raw.trim();
    if s.len() == 8 && s.bytes().all(|b| b.is_ascii_digit()) {
        return Some(format!("{}-{}-{}", &s[0..4], &s[4..6], &s[6..8]));
    }
    if s.len() >= 10 {
        let bytes = s.as_bytes();
        if bytes[4] == b'-'
            && bytes[7] == b'-'
            && bytes[0..4].iter().all(|b| b.is_ascii_digit())
            && bytes[5..7].iter().all(|b| b.is_ascii_digit())
            && bytes[8..10].iter().all(|b| b.is_ascii_digit())
        {
            return Some(s[..10].to_string());
        }
    }
    None
}

fn extract_category_name(obj: &Value) -> Option<String> {
    obj.get("categories")
        .and_then(|c| c.as_array())
        .and_then(|arr| arr.first())
        .and_then(|c| non_empty_str(c.get("name")))
        .or_else(|| non_empty_str(obj.get("category").and_then(|c| c.get("name"))))
        .or_else(|| non_empty_str(obj.get("category")))
        .map(str::to_string)
}

fn extract_thumbnail_url_from_val(obj: &Value) -> Option<String> {
    non_empty_str(obj.get("thumbnail_url"))
        .or_else(|| {
            obj.get("thumbnail").and_then(|t| {
                non_empty_str(Some(t))
                    .or_else(|| non_empty_str(t.get("src")))
                    .or_else(|| non_empty_str(t.get("url")))
            })
        })
        .map(str::to_string)
}

fn extract_views_from_val(obj: &Value) -> Option<u64> {
    for key in ["views", "view_count", "viewer_count"] {
        if let Some(v) = obj.get(key) {
            if let Some(n) = v.as_u64() {
                if n > 0 {
                    return Some(n);
                }
            } else if let Some(s) = v.as_str() {
                if let Ok(n) = s.trim().parse::<u64>() {
                    if n > 0 {
                        return Some(n);
                    }
                }
            }
        }
    }
    None
}

pub fn looks_like_supported_preview_url(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.len() < 12 {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    let is_kick = lower.contains("kick.com/")
        && (lower.contains("/videos/")
            || lower.contains("/video/")
            || lower.contains("/clips/")
            || lower.contains("/clip/")
            || lower.contains("clip="));
    let is_direct_media = (lower.starts_with("http://") || lower.starts_with("https://"))
        && (lower.contains(".m3u8") || lower.contains(".mp4"));
    is_kick || is_direct_media
}

/// Pure representation of a parsed Kick VOD, Clip, or direct media URL.
#[derive(Debug, PartialEq, Eq)]
pub enum ParsedKickUrl<'a> {
    DirectMedia { url: &'a str, is_mp4: bool },
    Clip { user: &'a str, clip_id: &'a str },
    Vod { user: &'a str, uuid: &'a str },
    Unknown,
}

/// Parses a Kick VOD URL, Clip URL (`/{user}/clips/{id}`, `/clips/{id}`, `?clip={id}`),
/// or direct `.m3u8` / `.mp4` media URL without performing any network I/O.
pub fn parse_kick_url(raw_url: &str) -> ParsedKickUrl<'_> {
    let trimmed = raw_url.trim();
    let lower_trimmed = trimmed.to_ascii_lowercase();
    if lower_trimmed.contains(".m3u8") || lower_trimmed.contains(".mp4") {
        let is_mp4 = lower_trimmed.contains(".mp4") && !lower_trimmed.contains(".m3u8");
        return ParsedKickUrl::DirectMedia {
            url: trimmed,
            is_mp4,
        };
    }

    let mut user = "";
    let mut uuid = "";
    let mut clip_id = "";

    // Check for ?clip= query param first
    if let Some(q_idx) = trimmed.find("clip=") {
        let after = &trimmed[q_idx + 5..];
        clip_id = after.split(&['&', '#'][..]).next().unwrap_or("");
    }

    // Match the host case-insensitively while slicing the original string so IDs keep their case.
    if let Some(idx) = lower_trimmed.find("kick.com/") {
        let rest = &trimmed[idx + "kick.com/".len()..];
        let mut parts = rest.split('/');
        if let Some(p0) = parts.next() {
            let clean_p0 = p0.split(&['?', '#'][..]).next().unwrap_or("");
            if let Some(p1) = parts.next() {
                let clean_p1 = p1.split(&['?', '#'][..]).next().unwrap_or("");
                if clean_p1 == "videos" {
                    user = clean_p0;
                    uuid = parts
                        .next()
                        .unwrap_or("")
                        .split(&['?', '#'][..])
                        .next()
                        .unwrap_or("");
                } else if clean_p0 == "video" {
                    uuid = clean_p1;
                } else if clean_p1 == "clips" {
                    user = clean_p0;
                    clip_id = parts
                        .next()
                        .unwrap_or("")
                        .split(&['?', '#'][..])
                        .next()
                        .unwrap_or("");
                } else if clean_p0 == "clips" || clean_p0 == "clip" {
                    clip_id = clean_p1;
                }
            } else if !clean_p0.is_empty() {
                user = clean_p0;
            }
        }
    }

    if !clip_id.is_empty() {
        ParsedKickUrl::Clip { user, clip_id }
    } else if !uuid.is_empty() {
        ParsedKickUrl::Vod { user, uuid }
    } else {
        ParsedKickUrl::Unknown
    }
}

/// Kick v1/v2 payloads report VOD `duration` in milliseconds.
fn kick_duration_secs(duration: Option<&Value>) -> u64 {
    duration.and_then(|d| d.as_u64()).unwrap_or(0) / 1000
}

#[cfg(target_os = "android")]
fn ytdlp_extract_kick_fallback(
    _raw_url: &str,
    _tx: &Sender<WorkerEvent>,
) -> Option<ExtractedVodMeta> {
    None
}

#[cfg(not(target_os = "android"))]
fn ytdlp_extract_kick_fallback(
    raw_url: &str,
    tx: &Sender<WorkerEvent>,
) -> Option<ExtractedVodMeta> {
    let _ = tx.send(WorkerEvent::Log(
        "[extractor] Trying yt-dlp metadata extraction fallback...".to_string(),
    ));
    let mut cmd = deps::tool_command(Tool::YtDlp);
    cmd.args([
        "--dump-single-json",
        "--no-warnings",
        "--no-playlist",
        "--",
        raw_url,
    ])
    .stdin(Stdio::null())
    .stdout(Stdio::piped())
    .stderr(Stdio::null());

    #[cfg(target_os = "windows")]
    cmd.creation_flags(CREATE_NO_WINDOW);

    let out = cmd.output().ok()?;
    if !out.status.success() {
        return None;
    }
    let val: Value = serde_json::from_slice(&out.stdout).ok()?;
    let m3u8_url = non_empty_str(val.get("manifest_url"))
        .or_else(|| non_empty_str(val.get("url")))?
        .to_string();

    let channel_slug = non_empty_str(val.get("channel"))
        .or_else(|| non_empty_str(val.get("uploader")))
        .or_else(|| non_empty_str(val.get("creator")))
        .unwrap_or("kick_vod")
        .to_string();
    let session_title = non_empty_str(val.get("title"))
        .or_else(|| non_empty_str(val.get("fulltitle")))
        .unwrap_or(&channel_slug)
        .to_string();
    let duration_f64 = val
        .get("duration")
        .and_then(|d| d.as_f64().or_else(|| d.as_u64().map(|u| u as f64)))
        .filter(|&d| d.is_finite() && d > 0.0);
    let duration_secs = duration_f64.map(|f| f as u64).unwrap_or(0);
    let duration_formatted = if duration_secs > 0 {
        format!(
            "{:02}:{:02}:{:02}",
            duration_secs / 3600,
            (duration_secs % 3600) / 60,
            duration_secs % 60
        )
    } else {
        "Full VOD".to_string()
    };
    let thumbnail_url = extract_thumbnail_url_from_val(&val);
    let published_at = non_empty_str(val.get("upload_date"))
        .or_else(|| non_empty_str(val.get("release_date")))
        .and_then(format_kick_date);
    let category = extract_category_name(&val);
    let views = extract_views_from_val(&val);
    let lower_raw = raw_url.to_ascii_lowercase();
    let is_clip =
        lower_raw.contains("/clips/") || lower_raw.contains("/clip/") || lower_raw.contains("clip=");

    Some(ExtractedVodMeta {
        m3u8_url,
        channel_slug,
        session_title,
        duration_formatted,
        duration_secs: duration_f64,
        source_type: "yt-dlp fallback".to_string(),
        thumbnail_url,
        published_at,
        category,
        views,
        is_clip,
        variants: Vec::new(),
        preview_stream_url: None,
        preview_segments: Arc::new(Vec::new()),
    })
}

/// Extracts Clip metadata and stream URL from Kick API v2 (`https://kick.com/api/v2/clips/{clip_id}`).
fn extract_kick_clip(
    client: &reqwest::blocking::Client,
    user_hint: &str,
    clip_id: &str,
    raw_url: &str,
    tx: &Sender<WorkerEvent>,
) -> Result<ExtractedVodMeta, String> {
    let _ = tx.send(WorkerEvent::Log(format!(
        "[extractor] Fetching Kick clip metadata for '{}'...",
        clip_id
    )));
    let clip_api = format!("https://kick.com/api/v2/clips/{}", clip_id);
    if let Ok((val, via_proxy)) = get_kick_json(client, &clip_api, Some(tx)) {
        let clip_obj = val.get("clip").unwrap_or(&val);
        let stream_url = non_empty_str(clip_obj.get("clip_url"))
            .or_else(|| non_empty_str(clip_obj.get("video_url")))
            .or_else(|| non_empty_str(clip_obj.get("source")));

        if let Some(m3u8_url) = stream_url {
            if via_proxy && !is_trusted_kick_stream_url(m3u8_url) {
                let _ = tx.send(WorkerEvent::Log(
                    "[extractor error] Refused untrusted clip stream URL returned by fallback proxy."
                        .to_string(),
                ));
            } else {
                let channel_slug =
                    non_empty_str(clip_obj.get("channel").and_then(|c| c.get("username")))
                        .or_else(|| {
                            non_empty_str(clip_obj.get("channel").and_then(|c| c.get("slug")))
                        })
                        .unwrap_or(if user_hint.is_empty() {
                            "kick_clip"
                        } else {
                            user_hint
                        })
                        .to_string();

                let session_title = non_empty_str(clip_obj.get("title"))
                    .unwrap_or(clip_id)
                    .to_string();

                let duration_f64 = clip_obj
                    .get("duration")
                    .and_then(|d| d.as_f64().or_else(|| d.as_u64().map(|u| u as f64)))
                    .filter(|&d| d.is_finite() && d > 0.0);
                let duration_secs = duration_f64.map(|f| f as u64).unwrap_or(0);
                let duration_formatted = if duration_secs > 0 {
                    format!(
                        "{:02}:{:02}:{:02}",
                        duration_secs / 3600,
                        (duration_secs % 3600) / 60,
                        duration_secs % 60
                    )
                } else {
                    "Clip".to_string()
                };

                let thumbnail_url = extract_thumbnail_url_from_val(clip_obj);
                let published_at = non_empty_str(clip_obj.get("created_at"))
                    .or_else(|| non_empty_str(clip_obj.get("started_at")))
                    .and_then(format_kick_date);
                let category = extract_category_name(clip_obj);
                let views = extract_views_from_val(clip_obj);

                return Ok(ExtractedVodMeta {
                    m3u8_url: m3u8_url.to_string(),
                    channel_slug,
                    session_title,
                    duration_formatted,
                    duration_secs: duration_f64,
                    source_type: "Kick Clip API".to_string(),
                    thumbnail_url,
                    published_at,
                    category,
                    views,
                    is_clip: true,
                    variants: Vec::new(),
                    preview_stream_url: None,
                    preview_segments: Arc::new(Vec::new()),
                });
            }
        }
    }

    if let Some(meta) = ytdlp_extract_kick_fallback(raw_url, tx) {
        return Ok(meta);
    }
    Err(format!("Could not extract Kick clip '{}'", clip_id))
}

/// Extracts Master M3U8 and metadata from a Kick VOD or Clip URL.
/// Full port of https://github.com/mortyobnoxious/kickvod-extractor
pub fn extract_kick_vod(
    raw_url: &str,
    tx: &Sender<WorkerEvent>,
) -> Result<ExtractedVodMeta, String> {
    let trimmed = raw_url.trim();
    let (user, uuid) = match parse_kick_url(trimmed) {
        ParsedKickUrl::DirectMedia { url, is_mp4 } => {
            let fallback_title = url
                .rsplit('/')
                .next()
                .and_then(|s| s.split(&['?', '#'][..]).next())
                .and_then(|s| {
                    s.strip_suffix(".m3u8")
                        .or_else(|| s.strip_suffix(".mp4"))
                        .or(Some(s))
                })
                .filter(|s| !s.is_empty() && *s != "master" && *s != "playlist")
                .unwrap_or(if is_mp4 {
                    "Kick_Clip"
                } else {
                    "Kick_HLS_Stream"
                })
                .to_string();
            return Ok(ExtractedVodMeta {
                m3u8_url: url.to_string(),
                channel_slug: "kick_stream".to_string(),
                session_title: fallback_title,
                duration_formatted: if is_mp4 { "Clip" } else { "Live/VOD" }.to_string(),
                duration_secs: None,
                source_type: if is_mp4 {
                    "Direct MP4 URL"
                } else {
                    "Direct M3U8 URL"
                }
                .to_string(),
                thumbnail_url: None,
                published_at: None,
                category: None,
                views: None,
                is_clip: is_mp4,
                variants: Vec::new(),
                preview_stream_url: None,
                preview_segments: Arc::new(Vec::new()),
            });
        }
        ParsedKickUrl::Clip { user, clip_id } => {
            let client = shared_http_client()?;
            return extract_kick_clip(client, user, clip_id, trimmed, tx);
        }
        ParsedKickUrl::Vod { user, uuid } => (user, uuid),
        ParsedKickUrl::Unknown => {
            if let Some(meta) = ytdlp_extract_kick_fallback(trimmed, tx) {
                return Ok(meta);
            }
            return Err(
                "Invalid Kick VOD/Clip URL (expected https://kick.com/{channel}/videos/{uuid})"
                    .to_string(),
            );
        }
    };

    let client = shared_http_client()?;

    // 1. Try v1/video/{uuid} first, then fallback to v2/channels/{user}/videos and v1/channels/{user}
    let v1_url = format!("https://kick.com/api/v1/video/{}", uuid);
    let mut vod_via_proxy = false;
    let mut vod_obj: Option<Value> = match get_kick_json(client, &v1_url, None) {
        Ok((val, used_proxy)) => {
            vod_via_proxy = used_proxy;
            Some(val)
        }
        Err(_) => None,
    };
    let mut v2_matched_obj: Option<Value> = None;
    let mut api_err_opt: Option<String> = None;

    if vod_obj.is_none() && !user.is_empty() {
        let _ = tx.send(WorkerEvent::Log(format!(
            "[extractor] Querying v2 channel videos for '{}' (UUIDv7 lookup)...",
            user
        )));

        let mut video_items: Vec<Value> = Vec::new();
        let v2_url = format!("https://kick.com/api/v2/channels/{}/videos", user);
        match get_kick_json(client, &v2_url, Some(tx)) {
            Ok((Value::Array(arr), used_proxy)) => {
                vod_via_proxy |= used_proxy;
                video_items = arr;
            }
            Ok(_) => {}
            Err(e) => {
                api_err_opt = Some(e);
                let _ = tx.send(WorkerEvent::Log(format!(
                    "[extractor] v2 lookup failed, trying v1 channel endpoint for '{}'...",
                    user
                )));
                let v1_ch_url = format!("https://kick.com/api/v1/channels/{}", user);
                if let Ok((mut ch_val, used_proxy)) = get_kick_json(client, &v1_ch_url, Some(tx)) {
                    vod_via_proxy |= used_proxy;
                    if let Some(Value::Array(arr)) = ch_val
                        .as_object_mut()
                        .and_then(|m| m.remove("previous_livestreams"))
                    {
                        video_items = arr;
                    }
                }
            }
        }

        let channel_id_opt = video_items
            .first()
            .and_then(|v| v.get("channel_id"))
            .and_then(|c| c.as_u64());

        if !video_items.is_empty() {
            let uuid_time_ms = uuid_prefix_timestamp_ms(uuid);

            for v in video_items {
                let vod_id_match = v.get("vod_id").and_then(|s| s.as_str()) == Some(uuid)
                    || v.get("id").and_then(|s| s.as_str()) == Some(uuid);
                let video_uuid_match = v
                    .get("video")
                    .and_then(|vid| vid.get("uuid"))
                    .and_then(|s| s.as_str())
                    == Some(uuid);

                let time_match = if uuid_time_ms > 0 {
                    let date_str = v
                        .get("video")
                        .and_then(|vid| vid.get("created_at"))
                        .and_then(|s| s.as_str())
                        .or_else(|| v.get("created_at").and_then(|s| s.as_str()))
                        .or_else(|| v.get("start_time").and_then(|s| s.as_str()))
                        .unwrap_or("");
                    if let Some(dt) = parse_kick_utc(date_str) {
                        (dt.timestamp_ms - uuid_time_ms).abs() < 30_000
                    } else {
                        false
                    }
                } else {
                    false
                };

                if vod_id_match || video_uuid_match || time_match {
                    let has_source = v
                        .get("source")
                        .and_then(|s| s.as_str())
                        .map(|s| !s.is_empty())
                        .unwrap_or(false);
                    if !has_source {
                        if let Some(inner_uuid) = v
                            .get("video")
                            .and_then(|vid| vid.get("uuid"))
                            .and_then(|s| s.as_str())
                        {
                            let inner_v1 = format!("https://kick.com/api/v1/video/{}", inner_uuid);
                            if let Ok((v1_res, used_proxy)) = get_kick_json(client, &inner_v1, None)
                            {
                                vod_via_proxy |= used_proxy;
                                vod_obj = Some(v1_res);
                            }
                        }
                    }
                    v2_matched_obj = Some(v);
                    break;
                }
            }
        }

        let needs_web_meta = v2_matched_obj.is_none()
            || v2_matched_obj
                .as_ref()
                .and_then(extract_thumbnail_url_from_val)
                .map(|t| t.contains("/channels/"))
                .unwrap_or(true);
        if needs_web_meta {
            if let Some(ch_id) = channel_id_opt {
                let web_url = format!("https://web.kick.com/api/v1/channels/{}/videos", ch_id);
                if let Ok((web_val, used_proxy)) = get_kick_json(client, &web_url, None) {
                    vod_via_proxy |= used_proxy;
                    if let Some(arr) = web_val.get("data").and_then(|d| d.as_array()) {
                        if let Some(matched) = arr
                            .iter()
                            .find(|item| item.get("id").and_then(|s| s.as_str()) == Some(uuid))
                        {
                            v2_matched_obj = Some(matched.clone());
                        }
                    }
                }
            }
        }
    }

    let vod = match vod_obj.as_ref().or(v2_matched_obj.as_ref()) {
        Some(v) => v,
        None => {
            if let Some(meta) = ytdlp_extract_kick_fallback(trimmed, tx) {
                return Ok(meta);
            }
            return Err(api_err_opt.unwrap_or_else(|| "VOD not found in Kick database".to_string()));
        }
    };

    let ls = vod.get("livestream").or(v2_matched_obj.as_ref());

    let channel_slug = non_empty_str(ls.and_then(|l| l.get("channel")).and_then(|c| c.get("slug")))
        .or_else(|| non_empty_str(vod.get("channel").and_then(|c| c.get("slug"))))
        .unwrap_or(if user.is_empty() { "kick_vod" } else { user })
        .to_string();

    // Pull the actual VOD/Clip title from all possible Kick v1 & v2 fields
    let session_title = non_empty_str(ls.and_then(|l| l.get("session_title")))
        .or_else(|| non_empty_str(ls.and_then(|l| l.get("title"))))
        .or_else(|| non_empty_str(vod.get("session_title")))
        .or_else(|| non_empty_str(vod.get("title")))
        .or_else(|| {
            non_empty_str(
                v2_matched_obj
                    .as_ref()
                    .and_then(|m| m.get("session_title").or_else(|| m.get("title"))),
            )
        })
        .or_else(|| {
            non_empty_str(
                vod.get("video")
                    .and_then(|v| v.get("session_title").or_else(|| v.get("title"))),
            )
        })
        .map(str::to_string)
        .unwrap_or_else(|| format!("{} - {}", channel_slug, uuid));

    let total_secs = kick_duration_secs(
        ls.and_then(|l| l.get("duration"))
            .or_else(|| vod.get("duration")),
    );
    let duration_formatted = if total_secs > 0 {
        format!(
            "{:02}:{:02}:{:02}",
            total_secs / 3600,
            (total_secs % 3600) / 60,
            total_secs % 60
        )
    } else {
        "Full VOD".to_string()
    };

    let duration_secs_opt = if total_secs > 0 {
        Some(total_secs as f64)
    } else {
        None
    };

    let thumbnail_url = ls
        .and_then(extract_thumbnail_url_from_val)
        .or_else(|| extract_thumbnail_url_from_val(vod))
        .or_else(|| v2_matched_obj.as_ref().and_then(extract_thumbnail_url_from_val));

    let published_at = [
        ls.and_then(|l| l.get("start_time")).and_then(|s| s.as_str()),
        ls.and_then(|l| l.get("created_at")).and_then(|s| s.as_str()),
        vod.get("start_time").and_then(|s| s.as_str()),
        vod.get("created_at").and_then(|s| s.as_str()),
        v2_matched_obj
            .as_ref()
            .and_then(|m| m.get("start_time").or_else(|| m.get("created_at")))
            .and_then(|s| s.as_str()),
    ]
    .into_iter()
    .flatten()
    .find_map(format_kick_date);

    let category = ls
        .and_then(extract_category_name)
        .or_else(|| extract_category_name(vod))
        .or_else(|| v2_matched_obj.as_ref().and_then(extract_category_name));

    let views = extract_views_from_val(vod)
        .or_else(|| ls.and_then(extract_views_from_val))
        .or_else(|| v2_matched_obj.as_ref().and_then(extract_views_from_val));

    // 2. Direct source URL from Kick API (v1 or v2)
    let direct_source = non_empty_str(vod.get("source")).or_else(|| {
        non_empty_str(v2_matched_obj.as_ref().and_then(|m| m.get("source")))
    });

    if let Some(src) = direct_source {
        if vod_via_proxy && !is_trusted_kick_stream_url(src) {
            let _ = tx.send(WorkerEvent::Log(
                "[extractor error] Refused untrusted stream URL returned by fallback proxy."
                    .to_string(),
            ));
        } else {
            return Ok(ExtractedVodMeta {
                m3u8_url: src.to_string(),
                channel_slug,
                session_title,
                duration_formatted,
                duration_secs: duration_secs_opt,
                source_type: "Source URL from API".to_string(),
                thumbnail_url,
                published_at,
                category,
                views,
                is_clip: false,
                variants: Vec::new(),
                preview_stream_url: None,
                preview_segments: Arc::new(Vec::new()),
            });
        }
    }

    // 3. Reconstruct AWS IVS path from thumbnail & UTC timestamp + prefixes.json
    if let Some(m3u8_url) = fetch_watch_page_manifest(client, trimmed, tx) {
        let _ = tx.send(WorkerEvent::Log(format!(
            "[extractor] Resolved playback URL from watch page: {}",
            m3u8_url
        )));
        return Ok(ExtractedVodMeta {
            m3u8_url,
            channel_slug,
            session_title,
            duration_formatted,
            duration_secs: duration_secs_opt,
            source_type: "Kick watch page".to_string(),
            thumbnail_url,
            published_at,
            category,
            views,
            is_clip: false,
            variants: Vec::new(),
            preview_stream_url: None,
            preview_segments: Arc::new(Vec::new()),
        });
    }

    let thumb_str = thumbnail_url.as_deref().unwrap_or("");

    let Some((session, segment)) = extract_thumb_ids(thumb_str) else {
        #[cfg(target_os = "android")]
        if let Some(m3u8_url) = crate::jni_bridge::android_extract_vod_manifest(raw_url) {
            let _ = tx.send(WorkerEvent::Log(format!(
                "[extractor] Resolved VOD manifest via WebView vod_session: {}",
                m3u8_url
            )));
            return Ok(ExtractedVodMeta {
                m3u8_url,
                channel_slug,
                session_title,
                duration_formatted,
                duration_secs: duration_secs_opt,
                source_type: "WebView vod_session".to_string(),
                thumbnail_url,
                published_at,
                category,
                views,
                is_clip: false,
                variants: Vec::new(),
                preview_stream_url: None,
                preview_segments: Arc::new(Vec::new()),
            });
        }
        return Err("Thumbnail session/segment extraction failed".to_string());
    };

    let mut candidate_paths: Vec<String> = Vec::with_capacity(4);
    for raw_ts in [
        ls.and_then(|l| l.get("start_time")).and_then(|s| s.as_str()),
        ls.and_then(|l| l.get("created_at")).and_then(|s| s.as_str()),
        vod.get("start_time").and_then(|s| s.as_str()),
        vod.get("created_at").and_then(|s| s.as_str()),
    ]
    .into_iter()
    .flatten()
    {
        if let Some(dt) = parse_kick_utc(raw_ts) {
            let ivs_path = format!(
                "ivs/v1/{}/{}/{}/{}/media/hls/master.m3u8",
                AWS_ID,
                session,
                dt.ivs_time_path(),
                segment
            );
            if !candidate_paths.contains(&ivs_path) {
                candidate_paths.push(ivs_path);
            }
        }
    }

    if candidate_paths.is_empty() {
        return Err("Could not parse VOD creation timestamp".to_string());
    }

    let _ = tx.send(WorkerEvent::Log(
        "[extractor] Testing direct AWS IVS stream URL...".to_string(),
    ));
    for ivs_path in &candidate_paths {
        let direct_url = format!("https://stream.kick.com/{}", ivs_path);
        if test_m3u8_url(client, &direct_url) {
            return Ok(ExtractedVodMeta {
                m3u8_url: direct_url,
                channel_slug,
                session_title,
                duration_formatted,
                duration_secs: duration_secs_opt,
                source_type: "Direct URL (no prefix)".to_string(),
                thumbnail_url,
                published_at,
                category,
                views,
                is_clip: false,
                variants: Vec::new(),
                preview_stream_url: None,
                preview_segments: Arc::new(Vec::new()),
            });
        }
    }

    let prefixes = get_cached_prefixes(client, tx)?;
    for prefix in prefixes {
        for ivs_path in &candidate_paths {
            let candidate_url = if prefix.is_empty() {
                format!("https://stream.kick.com/{}", ivs_path)
            } else {
                format!("https://stream.kick.com/{}/{}", prefix, ivs_path)
            };
            if test_m3u8_url(client, &candidate_url) {
                return Ok(ExtractedVodMeta {
                    m3u8_url: candidate_url,
                    channel_slug,
                    session_title,
                    duration_formatted,
                    duration_secs: duration_secs_opt,
                    source_type: format!("Found with prefix: {}", prefix),
                    thumbnail_url,
                    published_at,
                    category,
                    views,
                    is_clip: false,
                    variants: Vec::new(),
                    preview_stream_url: None,
                    preview_segments: Arc::new(Vec::new()),
                });
            }
        }
    }

    Err("No working M3U8 URL found with available prefixes".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::fs;
    use std::sync::mpsc::channel;

    #[test]
    fn sanitize_filename_removes_forbidden_and_control_chars() {
        assert_eq!(
            sanitize_filename("Stream: Part 1 / 2 * <Live>? \"Test\" | \\end\n", "fallback"),
            "Stream Part 1 2 Live Test end"
        );
    }

    #[test]
    fn sanitize_filename_handles_empty_dots_and_fallback() {
        assert_eq!(sanitize_filename("   ...  ", "channel_VOD"), "channel_VOD");
        assert_eq!(sanitize_filename("", "  .fallback.  "), "fallback");
        assert_eq!(sanitize_filename("Title...", "fallback"), "Title");
    }

    #[test]
    fn sanitize_filename_guards_windows_reserved_device_names() {
        for reserved in ["CON", "con", "Prn", "AUX", "nul", "COM1", "com9", "LPT1", "lpt9"] {
            assert_eq!(sanitize_filename(reserved, "fallback"), "Kick_VOD");
        }
        assert_eq!(sanitize_filename("CON_stream", "fallback"), "CON_stream");
    }

    #[test]
    fn sanitize_filename_caps_length_at_150_chars() {
        let long_title = "a".repeat(220);
        assert_eq!(sanitize_filename(&long_title, "fallback").len(), 150);
    }

    #[test]
    fn build_output_filepath_disambiguates_duplicates() {
        let base = std::env::temp_dir().join(format!(
            "fivekd_test_out_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).unwrap();
        let dir_str = base.display().to_string();

        let first = build_output_filepath(&dir_str, "My VOD", "streamer", "mkv");
        assert_eq!(first, base.join("My VOD.mkv").display().to_string());
        fs::write(&first, b"1").unwrap();

        let second = build_output_filepath(&dir_str, "My VOD", "streamer", "mkv");
        assert_eq!(second, base.join("My VOD (1).mkv").display().to_string());
        fs::write(&second, b"2").unwrap();

        let third = build_output_filepath(&dir_str, "My VOD", "streamer", "mkv");
        assert_eq!(third, base.join("My VOD (2).mkv").display().to_string());

        // Direct file path passthrough
        let explicit = base.join("custom.mp4").display().to_string();
        assert_eq!(
            build_output_filepath(&explicit, "Ignored", "streamer", "mkv"),
            explicit
        );

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn parse_kick_utc_parses_space_and_iso_timestamps() {
        let epoch = parse_kick_utc("1970-01-01 00:00:00").unwrap();
        assert_eq!(epoch.timestamp_ms, 0);
        assert_eq!(epoch.ivs_time_path(), "1970/1/1/0/0");

        let dt = parse_kick_utc("2026-11-13 04:48:06").unwrap();
        assert_eq!(dt.year, 2026);
        assert_eq!(dt.month, 11);
        assert_eq!(dt.day, 13);
        assert_eq!(dt.hour, 4);
        assert_eq!(dt.minute, 48);
        assert_eq!(dt.ivs_time_path(), "2026/11/13/4/48");

        let iso = parse_kick_utc("2026-11-13T04:48:07.000000Z").unwrap();
        assert_eq!(iso.timestamp_ms - dt.timestamp_ms, 1000);
    }

    #[test]
    fn parse_kick_utc_rejects_malformed_inputs() {
        assert!(parse_kick_utc("").is_none());
        assert!(parse_kick_utc("2026-13-01 00:00:00").is_none());
        assert!(parse_kick_utc("2026-00-01 00:00:00").is_none());
        assert!(parse_kick_utc("2026-11-13 25:00:00").is_none());
        assert!(parse_kick_utc("2026/11/13 04:48:06").is_none());
        assert!(parse_kick_utc("not-a-timestamp-at-all").is_none());
    }

    #[test]
    fn parse_kick_url_handles_real_vod_clip_and_direct_shapes() {
        assert_eq!(
            parse_kick_url("https://kick.com/xqc/videos/01932456-789a-7bcd-ef01-23456789abcd"),
            ParsedKickUrl::Vod {
                user: "xqc",
                uuid: "01932456-789a-7bcd-ef01-23456789abcd",
            }
        );

        assert_eq!(
            parse_kick_url("https://kick.com/video/01932456-789a-7bcd-ef01-23456789abcd?t=120"),
            ParsedKickUrl::Vod {
                user: "",
                uuid: "01932456-789a-7bcd-ef01-23456789abcd",
            }
        );

        assert_eq!(
            parse_kick_url("https://kick.com/xqc/clips/clip_01JABCDEF123456"),
            ParsedKickUrl::Clip {
                user: "xqc",
                clip_id: "clip_01JABCDEF123456",
            }
        );

        assert_eq!(
            parse_kick_url("https://kick.com/xqc?clip=clip_01JABCDEF123456&foo=bar"),
            ParsedKickUrl::Clip {
                user: "xqc",
                clip_id: "clip_01JABCDEF123456",
            }
        );

        assert_eq!(
            parse_kick_url("https://stream.kick.com/ivs/v1/196233775518/abc/media/hls/master.m3u8"),
            ParsedKickUrl::DirectMedia {
                url: "https://stream.kick.com/ivs/v1/196233775518/abc/media/hls/master.m3u8",
                is_mp4: false,
            }
        );

        assert_eq!(
            parse_kick_url("https://clips.kick.com/clip_123.mp4"),
            ParsedKickUrl::DirectMedia {
                url: "https://clips.kick.com/clip_123.mp4",
                is_mp4: true,
            }
        );

        assert_eq!(
            parse_kick_url("https://example.com/unrelated"),
            ParsedKickUrl::Unknown
        );
    }

    #[test]
    fn parse_kick_url_accepts_capitalized_host_and_keeps_id_case() {
        assert_eq!(
            parse_kick_url("https://Kick.com/XQC/videos/01932456-789A-7BCD-EF01-23456789ABCD"),
            ParsedKickUrl::Vod {
                user: "XQC",
                uuid: "01932456-789A-7BCD-EF01-23456789ABCD",
            }
        );
        assert_eq!(
            parse_kick_url("HTTPS://KICK.COM/XQC/clips/clip_01JABCDEF123456"),
            ParsedKickUrl::Clip {
                user: "XQC",
                clip_id: "clip_01JABCDEF123456",
            }
        );
    }

    #[test]
    fn kick_duration_under_100_seconds_is_not_scaled() {
        let short = json!({ "duration": 42_000 });
        assert_eq!(kick_duration_secs(short.get("duration")), 42);
        let long = json!({ "duration": 5_400_000 });
        assert_eq!(kick_duration_secs(long.get("duration")), 5_400);
        assert_eq!(kick_duration_secs(None), 0);
    }

    #[test]
    fn finds_watch_page_manifest_and_rejects_untrusted_hosts() {
        let html = r#"<meta property="og:video" content="https://stream.kick.com/ivs/v1/196233775518/abc/media/hls/master.m3u8" />"#;
        assert_eq!(
            find_manifest_in_html(html).as_deref(),
            Some("https://stream.kick.com/ivs/v1/196233775518/abc/media/hls/master.m3u8")
        );

        let json_ld = r#"{"contentUrl":"https:\/\/stream.kick.com\/ivs\/v1\/196233775518\/abc\/media\/hls\/master.m3u8"}"#;
        assert_eq!(
            find_manifest_in_html(json_ld).as_deref(),
            Some("https://stream.kick.com/ivs/v1/196233775518/abc/media/hls/master.m3u8")
        );

        let unsafe_html = r#"<meta property="og:video" content="https://evil.com/master.m3u8" />"#;
        assert!(find_manifest_in_html(unsafe_html).is_none());
    }

    #[test]
    fn extract_kick_vod_direct_m3u8_and_mp4_without_network() {
        let (tx, _rx) = channel();
        let m3u8 = extract_kick_vod(
            "https://stream.kick.com/ivs/v1/196233775518/abc/media/hls/master.m3u8",
            &tx,
        )
        .unwrap();
        assert_eq!(m3u8.source_type, "Direct M3U8 URL");
        assert!(!m3u8.is_clip);
        assert_eq!(m3u8.session_title, "Kick_HLS_Stream");

        let mp4 = extract_kick_vod("https://clips.kick.com/epic_play.mp4?token=abc", &tx).unwrap();
        assert_eq!(mp4.source_type, "Direct MP4 URL");
        assert!(mp4.is_clip);
        assert_eq!(mp4.session_title, "epic_play");
    }

    #[test]
    fn trusted_kick_stream_url_blocks_untrusted_proxy_hosts() {
        assert!(is_trusted_kick_stream_url(
            "https://stream.kick.com/ivs/v1/123/master.m3u8"
        ));
        assert!(is_trusted_kick_stream_url(
            "https://clips.kick.com/clips/abc.mp4"
        ));
        assert!(is_trusted_kick_stream_url(
            "https://d1234.cloudfront.net/media/master.m3u8"
        ));
        assert!(!is_trusted_kick_stream_url(
            "http://stream.kick.com/master.m3u8"
        ));
        assert!(!is_trusted_kick_stream_url(
            "https://stream.kick.com.evil.com/master.m3u8"
        ));
        assert!(!is_trusted_kick_stream_url(
            "https://evil.com/master.m3u8"
        ));
        assert!(!is_trusted_kick_stream_url(
            "https://stream.kick.com@evil.com/master.m3u8"
        ));
    }
}
