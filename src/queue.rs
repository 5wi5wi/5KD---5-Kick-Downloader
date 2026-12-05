use crate::model::DownloadStatus;

/// Canonical URL string for dedupe and cache keys: no fragment, no trailing slash.
pub fn normalize_url(raw: &str) -> String {
    let trimmed = raw.trim();
    match reqwest::Url::parse(trimmed) {
        Ok(mut url) => {
            url.set_fragment(None);
            let path = url.path().trim_end_matches('/').to_string();
            url.set_path(&path);
            url.to_string()
        }
        Err(_) => trimmed.trim_end_matches('/').to_string(),
    }
}

/// Split pasted input into unique normalized URLs, preserving first-seen order.
pub fn split_urls(input: &str) -> Vec<String> {
    let mut urls: Vec<String> = Vec::new();
    for token in input.split_whitespace() {
        let normalized = normalize_url(token);
        if normalized.is_empty() || urls.iter().any(|existing| existing == &normalized) {
            continue;
        }
        urls.push(normalized);
    }
    urls
}

/// Index of the item the scheduler may start, if nothing is already active.
pub fn next_start_index(statuses: &[DownloadStatus], requested: &[bool]) -> Option<usize> {
    if statuses.contains(&DownloadStatus::Active) {
        return None;
    }
    statuses
        .iter()
        .zip(requested)
        .position(|(status, requested)| {
            matches!(
                status,
                DownloadStatus::Queued | DownloadStatus::Interrupted
            ) && *requested
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_urls_collapses_duplicates_and_keeps_first_seen_order() {
        let input = "https://kick.com/a/videos/one\n\
                     https://KICK.com/a/videos/one/\n\
                     https://kick.com/a/videos/two";
        let urls = split_urls(input);
        assert_eq!(
            urls,
            vec![
                "https://kick.com/a/videos/one",
                "https://kick.com/a/videos/two"
            ]
        );
    }

    #[test]
    fn scheduler_starts_first_requested_queued_item() {
        let statuses = [
            DownloadStatus::Queued,
            DownloadStatus::Queued,
            DownloadStatus::Queued,
        ];
        let requested = [false, true, true];
        assert_eq!(next_start_index(&statuses, &requested), Some(1));
    }

    #[test]
    fn scheduler_waits_while_a_download_is_active() {
        let statuses = [DownloadStatus::Active, DownloadStatus::Queued];
        let requested = [true, true];
        assert_eq!(next_start_index(&statuses, &requested), None);
    }

    #[test]
    fn scheduler_skips_items_that_were_not_started() {
        let statuses = [DownloadStatus::Queued, DownloadStatus::Queued];
        let requested = [false, false];
        assert_eq!(next_start_index(&statuses, &requested), None);
    }
}
