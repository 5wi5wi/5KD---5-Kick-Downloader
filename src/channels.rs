use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::PathBuf;

use crate::extract::get_kick_json;

const MAX_SEEN_IDS: usize = 4000;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FollowedChannel {
    pub slug: String,
    #[serde(default)]
    pub display_name: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub last_checked: Option<u64>,
    #[serde(default)]
    pub seen_ids: Vec<String>,
}

fn default_true() -> bool {
    true
}

impl FollowedChannel {
    pub fn new(slug: impl Into<String>) -> Self {
        let slug = slug.into();
        Self {
            display_name: slug.clone(),
            slug,
            enabled: true,
            last_checked: None,
            seen_ids: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChannelItem {
    pub id: String,
    pub url: String,
    pub title: String,
}

#[derive(Clone, Debug)]
pub struct ChannelPollResult {
    pub slug: String,
    pub items: Vec<ChannelItem>,
    pub error: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ChannelsState {
    #[serde(default)]
    pub channels: Vec<FollowedChannel>,
}

pub fn normalize_slug(raw: &str) -> Option<String> {
    // Drop `?query` / `#fragment` first so pasted channel URLs still validate as slugs.
    let trimmed = raw
        .trim()
        .trim_start_matches('@')
        .split(['?', '#'])
        .next()
        .unwrap_or_default()
        .trim_end_matches('/');
    if trimmed.is_empty() {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();
    let slug = if let Some(idx) = lower.find("kick.com/") {
        let rest = &trimmed[idx + "kick.com/".len()..];
        rest.split('/').next().unwrap_or_default()
    } else {
        trimmed.split('/').next().unwrap_or_default()
    };
    let slug = slug.trim().to_ascii_lowercase();
    let valid = !slug.is_empty()
        && slug
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
    valid.then_some(slug)
}

pub fn parse_vod_items(slug: &str, value: &Value) -> Vec<ChannelItem> {
    let array = value
        .as_array()
        .cloned()
        .or_else(|| value.get("data").and_then(Value::as_array).cloned())
        .unwrap_or_default();
    array
        .iter()
        .filter_map(|item| {
            let video = item.get("video").unwrap_or(item);
            let id = video
                .get("uuid")
                .and_then(Value::as_str)
                .or_else(|| item.get("vod_id").and_then(Value::as_str))
                .or_else(|| item.get("id").and_then(Value::as_str))?;
            let title = video
                .get("session_title")
                .and_then(Value::as_str)
                .or_else(|| video.get("title").and_then(Value::as_str))
                .or_else(|| item.get("title").and_then(Value::as_str))
                .unwrap_or("Untitled VOD");
            Some(ChannelItem {
                id: format!("vod:{}", id),
                url: format!("https://kick.com/{}/videos/{}", slug, id),
                title: title.to_string(),
            })
        })
        .collect()
}

pub fn parse_clip_items(slug: &str, value: &Value) -> Vec<ChannelItem> {
    let array = value
        .as_array()
        .cloned()
        .or_else(|| value.get("clips").and_then(Value::as_array).cloned())
        .or_else(|| value.get("data").and_then(Value::as_array).cloned())
        .unwrap_or_default();
    array
        .iter()
        .filter_map(|item| {
            let clip = item.get("clip").unwrap_or(item);
            let id = clip
                .get("id")
                .and_then(Value::as_str)
                .or_else(|| clip.get("clip_id").and_then(Value::as_str))?;
            let title = clip
                .get("title")
                .and_then(Value::as_str)
                .unwrap_or("Untitled clip");
            Some(ChannelItem {
                id: format!("clip:{}", id),
                url: format!("https://kick.com/{}/clips/{}", slug, id),
                title: title.to_string(),
            })
        })
        .collect()
}

/// Returns the unseen items and records them. First poll seeds the whole back catalogue.
pub fn take_new(channel: &mut FollowedChannel, items: &[ChannelItem], seed: bool) -> Vec<ChannelItem> {
    let mut fresh = Vec::new();
    for item in items {
        if channel.seen_ids.iter().any(|seen| seen == &item.id) {
            continue;
        }
        channel.seen_ids.push(item.id.clone());
        if !seed {
            fresh.push(item.clone());
        }
    }
    if channel.seen_ids.len() > MAX_SEEN_IDS {
        let excess = channel.seen_ids.len() - MAX_SEEN_IDS;
        channel.seen_ids.drain(0..excess);
    }
    fresh
}

pub fn fetch_channel_items(slug: &str) -> Result<Vec<ChannelItem>, String> {
    let vod_url = format!("https://kick.com/api/v2/channels/{}/videos", slug);
    let clip_url = format!("https://kick.com/api/v2/channels/{}/clips", slug);
    let videos = fetch_channel_endpoint(&vod_url, "videos", |value| parse_vod_items(slug, value));
    let clips = fetch_channel_endpoint(&clip_url, "clips", |value| parse_clip_items(slug, value));
    merge_channel_items(videos, clips)
}

/// Fetches one channel endpoint through the shared Kick API path (curl/proxy fallback).
fn fetch_channel_endpoint(
    url: &str,
    label: &str,
    parse: impl FnOnce(&Value) -> Vec<ChannelItem>,
) -> Result<Vec<ChannelItem>, String> {
    let client = crate::extract::shared_http_client()
        .map_err(|error| format!("{} request failed: {}", label, error))?;
    let (value, _) =
        get_kick_json(client, url, None).map_err(|error| format!("{} request failed: {}", label, error))?;
    Ok(parse(&value))
}

/// Both endpoints must succeed: a partial seeding poll would mark only half the catalogue as
/// seen and mass-download the remaining backlog on the next poll.
fn merge_channel_items(
    videos: Result<Vec<ChannelItem>, String>,
    clips: Result<Vec<ChannelItem>, String>,
) -> Result<Vec<ChannelItem>, String> {
    match (videos, clips) {
        (Ok(mut videos), Ok(clips)) => {
            videos.extend(clips);
            Ok(videos)
        }
        (Err(videos), Err(clips)) => Err(format!("{}; {}", videos, clips)),
        (Err(error), _) | (_, Err(error)) => Err(error),
    }
}

pub fn poll_enabled(channels: &[FollowedChannel]) -> Vec<ChannelPollResult> {
    channels
        .iter()
        .filter(|channel| channel.enabled)
        .map(|channel| match fetch_channel_items(&channel.slug) {
            Ok(items) => ChannelPollResult {
                slug: channel.slug.clone(),
                items,
                error: None,
            },
            Err(error) => ChannelPollResult {
                slug: channel.slug.clone(),
                items: Vec::new(),
                error: Some(error),
            },
        })
        .collect()
}

pub fn channels_file_path() -> PathBuf {
    crate::deps::app_data_dir()
        .unwrap_or_else(|| std::env::temp_dir().join("5kd"))
        .join("channels.json")
}

pub fn load_channels() -> ChannelsState {
    std::fs::read_to_string(channels_file_path())
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

pub fn save_channels(state: &ChannelsState) -> Result<(), String> {
    let path = channels_file_path();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|error| format!("could not create channel data directory: {}", error))?;
    }
    let json = serde_json::to_string_pretty(state)
        .map_err(|error| format!("could not serialize channels: {}", error))?;
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, json)
        .map_err(|error| format!("could not write channel state: {}", error))?;
    crate::session::rename_with_retry(&tmp, &path)
        .map_err(|error| format!("could not commit channel state: {}", error))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn item(id: &str) -> ChannelItem {
        ChannelItem {
            id: id.to_string(),
            url: format!("https://kick.com/x/videos/{}", id),
            title: id.to_string(),
        }
    }

    #[test]
    fn normalizes_plain_and_full_channel_urls() {
        assert_eq!(normalize_slug("@XQC"), Some("xqc".to_string()));
        assert_eq!(
            normalize_slug("https://kick.com/xqc/videos?tab=1"),
            Some("xqc".to_string())
        );
        assert_eq!(
            normalize_slug("https://Kick.com/XQC?tab=videos"),
            Some("xqc".to_string())
        );
        assert_eq!(
            normalize_slug("kick.com/xqc#clips"),
            Some("xqc".to_string())
        );
        assert_eq!(normalize_slug("xqc?tab=videos"), Some("xqc".to_string()));
        assert_eq!(normalize_slug("   "), None);
        assert_eq!(normalize_slug("bad slug"), None);
    }

    #[test]
    fn partial_channel_seed_failure_fails_whole_poll() {
        assert!(merge_channel_items(
            Err("videos request failed: HTTP 403".to_string()),
            Ok(vec![item("clip:1")]),
        )
        .is_err());
        assert!(merge_channel_items(
            Ok(vec![item("vod:1")]),
            Err("clips request failed: HTTP 500".to_string()),
        )
        .is_err());

        let merged =
            merge_channel_items(Ok(vec![item("vod:1")]), Ok(vec![item("clip:1")])).unwrap();
        assert_eq!(merged.len(), 2);
    }

    #[test]
    fn parses_vod_payload_shapes() {
        let payload = json!([
            {
                "video": {
                    "uuid": "0193-abc",
                    "session_title": "Ranked grind",
                    "created_at": "2026-01-01T00:00:00Z"
                }
            },
            { "id": "legacy", "title": "Old VOD" }
        ]);
        let items = parse_vod_items("xqc", &payload);
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].url, "https://kick.com/xqc/videos/0193-abc");
        assert_eq!(items[0].title, "Ranked grind");
        assert_eq!(items[1].id, "vod:legacy");
    }

    #[test]
    fn parses_clip_payload_shapes() {
        let payload = json!({ "clips": [{ "id": "clip_01", "title": "Clutch" }] });
        let items = parse_clip_items("xqc", &payload);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].id, "clip:clip_01");
        assert_eq!(items[0].url, "https://kick.com/xqc/clips/clip_01");
    }

    #[test]
    fn first_poll_seeds_without_returning_items() {
        let mut channel = FollowedChannel::new("xqc");
        let fresh = take_new(&mut channel, &[item("a"), item("b")], true);
        assert!(fresh.is_empty());
        assert_eq!(channel.seen_ids.len(), 2);
    }

    #[test]
    fn later_poll_returns_only_unseen_items() {
        let mut channel = FollowedChannel::new("xqc");
        channel.seen_ids = vec!["a".to_string()];
        let fresh = take_new(&mut channel, &[item("a"), item("b")], false);
        assert_eq!(fresh, vec![item("b")]);
        let repeat = take_new(&mut channel, &[item("a"), item("b")], false);
        assert!(repeat.is_empty());
    }

    #[test]
    fn seen_list_is_capped() {
        let mut channel = FollowedChannel::new("xqc");
        let items: Vec<_> = (0..MAX_SEEN_IDS + 10)
            .map(|index| item(&format!("id-{}", index)))
            .collect();
        take_new(&mut channel, &items, true);
        assert_eq!(channel.seen_ids.len(), MAX_SEEN_IDS);
        assert_eq!(channel.seen_ids[0], "id-10");
    }
}
