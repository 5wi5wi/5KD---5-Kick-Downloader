use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::deps;
use crate::model::DownloadStatus;

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct SessionJob {
    pub id: usize,
    pub source_url: String,
    pub title: String,
    pub url: String,
    pub output_path: String,
    pub resolved_output: Option<String>,
    pub saved_file_path: Option<String>,
    pub specs: String,
    pub progress: f32,
    pub status_text: String,
    pub status: DownloadStatus,
    pub start_requested: bool,
    pub start_time: String,
    pub end_time: String,
    pub resolution: String,
    pub container_ext: String,
}

impl Default for SessionJob {
    fn default() -> Self {
        Self {
            id: 0,
            source_url: String::new(),
            title: String::new(),
            url: String::new(),
            output_path: String::new(),
            resolved_output: None,
            saved_file_path: None,
            specs: String::new(),
            progress: 0.0,
            status_text: String::new(),
            status: DownloadStatus::Queued,
            start_requested: false,
            start_time: String::new(),
            end_time: String::new(),
            resolution: "1080p60".to_string(),
            container_ext: "mkv".to_string(),
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct SessionState {
    pub queue: Vec<SessionJob>,
    pub recent: Vec<SessionJob>,
}

impl SessionState {
    /// Restore active jobs as interrupted and decide which jobs may auto-start.
    pub fn restored(mut self, auto_resume: bool) -> Self {
        for job in &mut self.queue {
            match job.status {
                DownloadStatus::Active | DownloadStatus::Interrupted => {
                    job.status = DownloadStatus::Interrupted;
                    job.start_requested = auto_resume;
                }
                DownloadStatus::Queued => {}
                _ => {}
            }
        }
        self
    }
}

pub fn session_file_path() -> PathBuf {
    deps::app_data_dir()
        .unwrap_or_else(|| std::env::temp_dir().join("5kd"))
        .join("session.json")
}

pub fn load_session() -> SessionState {
    let Ok(bytes) = fs::read(session_file_path()) else {
        return SessionState::default();
    };
    serde_json::from_slice(&bytes).unwrap_or_default()
}

pub fn save_session(state: &SessionState) -> Result<(), String> {
    let path = session_file_path();
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Could not create session directory: {}", e))?;
    }
    let bytes = serde_json::to_vec_pretty(state)
        .map_err(|e| format!("Could not serialize session state: {}", e))?;
    let temp = path.with_extension("json.tmp");
    fs::write(&temp, bytes).map_err(|e| format!("Could not write session state: {}", e))?;
    rename_with_retry(&temp, &path).map_err(|e| format!("Could not commit session state: {}", e))
}

/// `fs::rename` with a short retry loop. Windows antivirus/indexers can briefly hold
/// the freshly written temp file, which shows up as a transient access-denied.
pub fn rename_with_retry(from: &Path, to: &Path) -> std::io::Result<()> {
    let mut last_err = None;
    for attempt in 0..5u64 {
        match fs::rename(from, to) {
            Ok(()) => return Ok(()),
            Err(error) => {
                last_err = Some(error);
                std::thread::sleep(Duration::from_millis(20 * (attempt + 1)));
            }
        }
    }
    Err(last_err.unwrap_or_else(|| std::io::Error::other("rename failed")))
}

/// True when `file_name` is one of yt-dlp's temp sidecars for `final_output`.
///
/// yt-dlp writes `<name>.part` / `<name>.ytdl` for a single stream, but split streams
/// (video+audio fragments) land next to it as `<stem>.f<id>.<ext>.part` / `.ytdl`,
/// where `<stem>` is the final output without its container extension.
pub fn is_partial_sidecar(final_output: &Path, file_name: &str) -> bool {
    if !(file_name.contains(".part") || file_name.contains(".ytdl")) {
        return false;
    }
    let Some(name) = final_output.file_name().and_then(|name| name.to_str()) else {
        return false;
    };
    if file_name.starts_with(name) {
        return true;
    }
    let Some(stem) = final_output.file_stem().and_then(|stem| stem.to_str()) else {
        return false;
    };
    file_name.starts_with(stem) && file_name.as_bytes().get(stem.len()) == Some(&b'.')
}

/// Delete yt-dlp's sidecar files and the final output only when partial data exists.
pub fn cleanup_partial_output(final_output: &Path) {
    let Some(parent) = final_output.parent() else {
        return;
    };
    let Ok(entries) = fs::read_dir(parent) else {
        return;
    };
    let mut removed_partial = false;
    for entry in entries.flatten() {
        let file_name = entry.file_name();
        let Some(file_name) = file_name.to_str() else {
            continue;
        };
        if is_partial_sidecar(final_output, file_name) && fs::remove_file(entry.path()).is_ok() {
            removed_partial = true;
        }
    }
    if removed_partial {
        let _ = fs::remove_file(final_output);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn job(id: usize, status: DownloadStatus, requested: bool) -> SessionJob {
        SessionJob {
            id,
            source_url: format!("https://kick.com/videos/{id}"),
            status,
            start_requested: requested,
            ..SessionJob::default()
        }
    }

    #[test]
    fn session_round_trips_queue_and_recent() {
        let state = SessionState {
            queue: vec![job(1, DownloadStatus::Queued, true)],
            recent: vec![job(2, DownloadStatus::Completed, false)],
        };
        let json = serde_json::to_string(&state).expect("serialize");
        let restored: SessionState = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(restored.queue.len(), 1);
        assert_eq!(restored.recent.len(), 1);
        assert_eq!(restored.queue[0].id, 1);
        assert_eq!(restored.recent[0].status, DownloadStatus::Completed);
    }

    #[test]
    fn active_jobs_restore_as_interrupted_and_resume_when_enabled() {
        let state = SessionState {
            queue: vec![job(1, DownloadStatus::Active, true)],
            ..SessionState::default()
        };
        let restored = state.restored(true);
        assert_eq!(restored.queue[0].status, DownloadStatus::Interrupted);
        assert!(restored.queue[0].start_requested);
    }

    #[test]
    fn auto_resume_off_only_blocks_interrupted_jobs() {
        let state = SessionState {
            queue: vec![
                job(1, DownloadStatus::Active, true),
                job(2, DownloadStatus::Queued, true),
                job(3, DownloadStatus::Queued, false),
            ],
            ..SessionState::default()
        };
        let restored = state.restored(false);
        assert!(!restored.queue[0].start_requested);
        assert!(restored.queue[1].start_requested);
        assert!(!restored.queue[2].start_requested);
    }

    #[test]
    fn cleanup_removes_partial_and_sidecar_files() {
        let dir = std::env::temp_dir().join(format!(
            "5kd_session_test_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        fs::create_dir_all(&dir).expect("mkdir");
        let output = dir.join("vod.mkv");
        fs::write(&output, b"final").expect("write final");
        fs::write(dir.join("vod.mkv.part"), b"partial").expect("write part");
        fs::write(dir.join("vod.mkv.ytdl"), b"meta").expect("write ytdl");
        fs::write(dir.join("other.mkv.part"), b"keep").expect("write other");

        cleanup_partial_output(&output);

        assert!(!output.exists());
        assert!(!dir.join("vod.mkv.part").exists());
        assert!(!dir.join("vod.mkv.ytdl").exists());
        assert!(dir.join("other.mkv.part").exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn cleanup_removes_split_stream_fragments() {
        let dir = std::env::temp_dir().join(format!(
            "5kd_split_test_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        fs::create_dir_all(&dir).expect("mkdir");
        let output = dir.join("vod.mkv");
        fs::write(&output, b"merged").expect("write final");
        fs::write(dir.join("vod.mkv.f137.mp4.part"), b"video").expect("write prefixed part");
        fs::write(dir.join("vod.f140.m4a.part"), b"audio").expect("write stem part");
        fs::write(dir.join("vod.f137.mp4.ytdl"), b"meta").expect("write stem ytdl");
        fs::write(dir.join("vod2.f137.mp4.part"), b"keep").expect("write sibling");

        cleanup_partial_output(&output);

        assert!(!output.exists());
        assert!(!dir.join("vod.mkv.f137.mp4.part").exists());
        assert!(!dir.join("vod.f140.m4a.part").exists());
        assert!(!dir.join("vod.f137.mp4.ytdl").exists());
        assert!(dir.join("vod2.f137.mp4.part").exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn partial_sidecar_matching_ignores_unrelated_files() {
        let output = Path::new("/tmp/vod.mkv");
        assert!(is_partial_sidecar(output, "vod.mkv.part"));
        assert!(is_partial_sidecar(output, "vod.mkv.ytdl"));
        assert!(is_partial_sidecar(output, "vod.f137.mp4.part"));
        assert!(is_partial_sidecar(output, "vod.f140.m4a.ytdl"));
        assert!(!is_partial_sidecar(output, "vod2.f137.mp4.part"));
        assert!(!is_partial_sidecar(output, "other.mkv.part"));
        assert!(!is_partial_sidecar(output, "vod.mkv"));
    }
}
