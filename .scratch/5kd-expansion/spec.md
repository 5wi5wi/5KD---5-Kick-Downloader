# 5KD Expansion Spec: Zero-Friction Capture Pipeline

## Problem Statement

5KD can extract and download Kick VODs, clips, and live HLS streams, but it still assumes the user has `yt-dlp` and `ffmpeg` installed and working. Casual viewers hit cryptic spawn failures. Every download starts immediately, so there is no way to line up several links. A long VOD that survives a crash or restart loses its place and must be restarted from zero. Following a channel still means manually checking it and pasting each new VOD. Smart paste preview exists, but it re-fetches on every repeated paste and does not refresh size estimates when quality changes.

The result is a downloader that works well for one prepared power user and poorly for the zero-friction, queue-driven, always-on workflow the product promises.

## Solution

Turn 5KD into a self-bootstrapping capture pipeline:

1. On launch, resolve or automatically install managed copies of `yt-dlp`, `ffmpeg`, and `ffprobe` inside the app data directory, with visible progress and a system-PATH fallback.
2. Keep the existing paste preview, but make it cached, de-duplicated, and aware of quality changes so it feels instant on repeat use and re-estimates size when the selected quality changes.
3. Add a persistent batch tray. Multiple URLs can be added at once, queued, started individually or together, paused, cancelled, and automatically resumed after a restart.
4. Persist each download job, including its final output path, quality, trim range, and progress, and resume interrupted jobs using yt-dlp's resumable partial files. Crash recovery restores the queue and continues where the file left off.
5. Let the user follow Kick channels client-side. A background watcher polls each followed channel, detects newly published VODs and clips, de-duplicates against a persisted seen set, and enqueues new items using the user's current quality and container rules. No server, account, or cloud component is involved.

All new UI follows the existing black surface, neon-green accent, zero-shadow, monospace-telemetry design language.

## User Stories

1. As a first-time user, I want 5KD to detect that `yt-dlp` and `ffmpeg` are missing when it starts, so that I am not left guessing why a download failed.
2. As a first-time user, I want the missing tools downloaded automatically into the app's own data folder, so that I do not have to install anything manually.
3. As a first-time user, I want to see download progress for each tool while it is being fetched, so that I know the app is working and not frozen.
4. As a first-time user, I want the app to use tools already available on my system PATH when present, so that it does not download duplicates.
5. As a user with a managed installation, I want the app to verify that the downloaded tools actually run, so that a corrupt download does not silently break downloads.
6. As a user with a failed bootstrap, I want a clear error and a Retry action, so that I can recover without restarting the app.
7. As a user, I want download, preview, and probe actions to resolve the same tool paths, so that internal features never disagree about which binary they use.
8. As a user pasting a URL, I want the preview to appear without an extra click, so that I can confirm I have the right VOD.
9. As a user pasting the same URL again, I want the preview to appear instantly from cache, so that repeat checks do not wait on the network.
10. As a user changing quality in the preview, I want the estimated file size to update immediately, so that I can choose a quality before downloading.
11. As a user with several links, I want to add multiple URLs at once, so that I can prepare a batch without repeated pasting.
12. As a user with several links, I want duplicate URLs in a batch to be ignored, so that I do not download the same VOD twice by accident.
13. As a user, I want each queued item to show its own title, quality, status, and progress, so that I can see what is waiting and what is running.
14. As a user, I want to start a queued item individually, so that I control the order.
15. As a user, I want to start all queued items at once, so that I do not have to click each one.
16. As a user, I want to cancel a queued item before it starts, so that it never hits the network.
17. As a user, I want to pause and resume an active download, so that I can free bandwidth temporarily without losing progress.
18. As a user, I want the next queued item to start automatically when a download finishes, so that a batch runs unattended.
19. As a user, I want the batch tray to survive closing and reopening the app, so that I do not lose my queue.
20. As a user whose app crashed during a long VOD, I want the download to resume from the partial file, so that I do not re-download hours of video.
21. As a user restarting the app, I want interrupted jobs restored, so that I can see what was running and continue it.
22. As a user restarting the app, I want interrupted jobs to resume automatically by default, so that recovery needs no attention.
23. As a user, I want a completed download removed from the active queue and kept in history, so that the queue stays focused.
24. As a user, I want a cancelled download to remove its partial data, so that abandoned files do not fill my disk.
25. As a user, I want to follow a Kick channel by name or URL, so that new uploads are found for me.
26. As a user, I want to unfollow a channel, so that it stops using my bandwidth and disk.
27. As a user, I want followed channels and their seen history persisted, so that restarts do not re-queue old videos.
28. As a user following a channel for the first time, I want only videos published after I followed it, so that the app does not flood my queue with the entire back catalogue.
29. As a user, I want a manual "Check now" action, so that I do not have to wait for the next poll.
30. As a user, I want the watcher to poll periodically without blocking the UI, so that the app stays responsive.
31. As a user, I want new channel videos enqueued with my current quality and container settings, so that I do not repeat configuration for every upload.
32. As a user, I want the watcher to handle a channel endpoint failure quietly and retry later, so that one bad channel does not stop the pipeline.
33. As a user, I want clip discovery as well as VOD discovery, so that short highlights are not missed.
34. As a user, I want a visible followed-channel list with last-check and enabled state, so that I can tell the watcher is alive.
35. As a user, I want every new surface to use the existing dark neon-green style, so that the app remains visually coherent.

## Implementation Decisions

### Managed tool resolution and bootstrap

- A new dependency module owns a three-tool catalog: `yt-dlp`, `ffmpeg`, and `ffprobe`.
- Managed tools live in a `bin` directory under the same per-user application data root already used for configuration. Each tool resolves at call time in this order: managed executable, then system PATH. Android keeps the current PATH behavior.
- Tool downloads are pinned to stable GitHub release assets, not a package manager. `yt-dlp` uses its official latest release assets. `ffmpeg` and `ffprobe` use the pinned `eugeneware/ffmpeg-static` release assets, which are direct binaries and need no archive extraction.
- A download writes to a temporary file, verifies it by running `--version`, then atomically renames it into the managed bin directory. Unix files are marked executable. Partial or invalid files are discarded and retried.
- Bootstrap state is modeled explicitly: `Unknown`, `Checking`, `Installing { tool, progress, status }`, `Ready { managed }`, and `Failed { message }`. It is displayed in a compact banner on the Downloads tab and mirrored into the terminal log.
- Bootstrap runs once in the background on launch when any tool is missing. Action-time guards resolve tools again before a download or preview starts; if installation is still running, the action is blocked with a clear status, and if it failed, a Retry control is offered.
- All shell-outs use the resolver instead of bare command names: the download engine, the yt-dlp metadata fallback, the ffprobe probe helper, and the frame preview helper.

### Smart paste preview hardening

- Preview metadata is cached in memory keyed by normalized source URL. Re-pasting a recently seen URL renders immediately from cache and refreshes only on explicit refresh or cache expiry.
- Changing the selected resolution while a preview is ready recomputes the estimated size from the cached variant metadata without re-extracting or re-probing.
- The existing debounce, request-id gating, trim seek bar, and metadata panel are preserved. No second preview pipeline is introduced.

### Batch queue

- The existing active-download collection becomes the single queue model. A download item gains `Queued` and `Interrupted` states alongside the current active, completed, failed, and cancelled states.
- Adding URLs splits input on newlines and whitespace, validates only supported Kick or direct-media URLs, and ignores normalized duplicates already in the queue. Adding does not immediately start work; it creates queued items.
- A single scheduler starts at most one network download at a time. It starts the next queued item when the current job reaches a terminal state. Starting an item manually respects the same one-at-a-time rule.
- The Download action keeps its current "start now" behavior by adding a queued item and immediately requesting a start. Bulk start, individual start, and bulk cancel operate on the queue.
- Each queued item carries its own quality, container, trim range, and output folder snapshot, so later changes to the global controls do not silently rewrite queued jobs.

### Persistence and resume

- Session state is persisted as JSON under the application data root. It contains queued and interrupted jobs plus a bounded archive of recent terminal jobs. Runtime handles such as thread flags and process IDs are not serialized.
- A job record stores a stable id, raw source URL, resolved metadata when known, final output path, quality, container, trim range, output folder, status, last known progress, and timestamps.
- A job is written as active when it starts and removed or marked terminal when it ends. A graceful cancel deletes the journal entry and yt-dlp partial files. A crash leaves the entry and partial files intact.
- On launch, interrupted jobs are restored as `Interrupted` and auto-queued. Auto-resume is a persisted setting, enabled by default; users can disable it and resume manually.
- Resume relies on yt-dlp's continue/partial behavior. The same resolved output path and command arguments are reused so yt-dlp finds its `.part` and fragment files. Progress on resume is reconciled from the partial data already on disk rather than restarting at zero.
- Completed jobs move to a bounded recent-history archive. The active queue and archive are capped so the state file cannot grow without limit.

### Channel auto-archive

- A new channel module owns followed-channel persistence: slug, display name, enabled flag, last checked time, and a bounded set of seen video/clip ids.
- The watcher polls each enabled channel on a background thread at a configurable interval, defaulting to five minutes, with a minimum of two minutes. A launch check runs shortly after startup.
- Discovery uses the Kick channel videos endpoint already used by extraction, plus the channel clips endpoint with tolerant parsing. A failed endpoint is logged and retried on the next cycle without disabling the channel.
- The first successful poll for a newly followed channel seeds the seen set without enqueueing, so the back catalogue is not dumped into the queue. Later polls enqueue only unseen ids.
- New items are enqueued through the same batch queue, using the user's current resolution and container settings, and are eligible for automatic start. Duplicate protection still applies.
- The UI adds a Channels sidebar tab with an input to follow by name or URL, a list of followed channels with enabled, last-checked, and seen counts, per-channel enable/remove controls, and a Check now action. The watcher state is shown with the existing status colors.
- Configuration gains serde-defaulted fields for auto-resume, auto-archive enablement, and poll interval so existing config files continue to load.

### Cross-cutting

- New events flow through the existing worker event channel and notifier so background work never touches egui state directly.
- New public types derive `Debug`, `Clone`, and serde traits where persisted; persisted structs use `#[serde(default)]` for additive compatibility.
- Module boundaries: a dependency module, a queue/session persistence module, a channel watcher module, and existing UI modules. No new frameworks, async runtimes, or backend services.

## Testing Decisions

- Test external behavior at the highest pure seams. New seams are few and each is independently useful: the dependency resolver/catalog, the session-state serializer and restore transitions, and the channel feed parser/diff.
- Prose-level seam check: these three modules plus the existing preview cache are the only new test surfaces. The egui rendering layer is verified manually because the project has no UI test harness; the downloader engine is verified through deterministic state transitions and a local file simulation rather than live Kick traffic.
- Good tests assert observable behavior: a managed binary wins over PATH, a downloaded tool is rejected when verification fails, a serialized queue restores equivalent jobs without runtime handles, interrupted jobs become resumable, a first poll seeds without enqueuing, a later poll enqueues only new ids, and duplicate URLs are collapsed.
- Unit tests live in `#[cfg(test)]` modules next to the code, following the existing probe and hls_download test style. Tests use descriptive names in Arrange-Act-Assert form. Network calls are not made in unit tests; feed JSON is supplied as fixtures.
- Prior art: the existing variant-picker test and probe parser tests.

## Out of Scope

- A backend service, user accounts, cloud sync, or server-side channel monitoring.
- Replacing yt-dlp or ffmpeg with a pure-Rust muxer, or changing the default output format/pipeline.
- Downloading ffmpeg builds with non-free components beyond the pinned static release.
- Concurrent multi-download scheduling, bandwidth limits, and per-job download speed controls.
- Automatic subtitle, chat, or thumbnail sidecar downloads.
- Backfilling a channel's existing catalogue when it is first followed.
- Migration of existing terminal log or completed history into the new archive beyond the current in-memory behavior.
- Android bootstrap and Android channel watching; the desktop feature set is the target, with Android continuing to use its existing native path.

## Further Notes

- The pinned ffmpeg static release is version 6.1.1. The asset names are direct per-platform binaries, so no archive or compression dependency is required.
- yt-dlp remains the primary download engine because it already handles Kick authentication, headers, and resumable partial fragments. The native HLS module is not repurposed for desktop downloads in this scope.
- Resume correctness depends on reusing the same final output path. The persisted job therefore records the resolved output path before the process starts.
- Kick's channel endpoints are unofficial and can change shape. Parsing must be tolerant and failure-isolated per channel and per feed.
- The terminal log remains the diagnostic escape hatch for bootstrap, resume, and watcher decisions.
