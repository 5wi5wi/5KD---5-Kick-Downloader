# 5KD — Product Discovery Brainstorm

> Multi-perspective ideation (PM · Designer · Engineer) for continuous discovery.
> Assumed objective: **make 5KD the default way Kick viewers keep broadcasts offline** — grow installs, repeat use, and retention without adding server infrastructure.
> Segment: casual Kick viewers and fans on personal desktops (Windows / Linux / macOS).
> If the real objective is different (e.g. monetization, creator tooling, mobile), re-rank the shortlist below.

---

## Opportunity framing

**Desired outcomes (assumed):**
- More successful first downloads per install (activation).
- More downloads per user per month (habit).
- Fewer abandoned installs caused by missing `yt-dlp` / `ffmpeg`.
- Word-of-mouth differentiation vs. command-line scripts and generic downloaders.

**Constraints from the product:**
- Native Rust + `eframe`/`egui`; no backend.
- Depends on system `yt-dlp` + `ffmpeg`/`ffprobe`.
- Single active download, single URL input, no library index.
- Strong existing assets: Kick-specific extraction, subscriber-only reconstruction, frame-accurate progress, in-app updater.

---

## Ideation — 15 ideas

### Product Manager (business value, strategy, customer impact)

1. **Zero-Install Dependency Bootstrap** — Detect missing `yt-dlp`/`ffmpeg` and auto-download pinned builds into the app data dir, with a one-click "Fix" screen.
2. **Multi-URL Batch Tray** — Paste a list of VODs/clips and queue them; the app downloads sequentially or in parallel with per-item status.
3. **Channel Auto-Archive** — Follow a channel and auto-download new VODs/clips on a schedule while the app runs, so users never miss a broadcast.
4. **Local Library Index** — Persist metadata (channel, title, date, duration, path, size) for every completed download and make it searchable/filterable.
5. **Creator / Clipper Export Presets** — One-click vertical (9:16), square, and highlight-length exports for TikTok / Shorts / Reels, positioned as a clipper tool, not just an archiver.

### Product Designer (experience, usability, delight)

6. **Smart Paste Preview** — On paste, resolve and show thumbnail, title, channel, duration, and available qualities *before* the download starts.
7. **Visual Trim Scrubber** — Replace typed `HH:MM:SS` with a timeline + draggable in/out markers and a live "selected duration" readout.
8. **Queue as Live Cards** — Each download becomes a card with its own progress, speed, pause/cancel/open-folder controls, instead of one global active slot.
9. **First-Run Dependency Doctor** — A single onboarding screen that checks tools, explains what's missing in plain language, and offers automated fixes.
10. **Completed Gallery** — Turn the Completed tab into a poster-thumbnail grid with play, reveal-in-folder, re-download, and "copy link" actions.

### Software Engineer (technical leverage, scalability)

11. **Native HLS Engine Path** — Promote the existing segment downloader to a first-class path so VOD/clip downloads work without `yt-dlp`, keeping it only as fallback.
12. **Resumable / Crash-Safe Downloads** — Persist partial segment state and resume after cancel, network loss, or app crash; clean up stale `.part` files.
13. **Parallel Segment Fetch with Retry/Backoff** — Replace/augment `yt-dlp -N 8` with a bounded worker pool, per-segment retries, and adaptive concurrency.
14. **Metadata Prefetch Cache** — Resolve Kick metadata concurrently and cache it (TTL) to make paste-preview instant and reduce API calls.
15. **Poster + Preview Sprite Generation** — Extract a thumbnail and timeline sprite via `ffmpeg` on completion for the library and trim scrubber.

---

## Prioritization

Scored against: strategic alignment · impact on outcomes · feasibility · differentiation.

| Rank | Idea | Alignment | Impact | Feasibility | Differentiation |
|------|------|-----------|--------|-------------|-----------------|
| 1 | Zero-Install Dependency Bootstrap | High | High | High | High |
| 2 | Smart Paste Preview | High | High | High | High |
| 3 | Multi-URL Batch Tray | High | High | Medium | Medium |
| 4 | Resumable / Crash-Safe Downloads | High | Medium–High | Medium | Medium |
| 5 | Channel Auto-Archive | High | High (retention) | Low–Medium | Very High |

Cut from the shortlist for now: Creator Export Presets (scope expansion into a different product), Completed Gallery (depends on Library Index), Native HLS-only path (large refactor; keep `yt-dlp` fallback), Parallel Segment Fetch (performance polish, not activation), Metadata Prefetch Cache (enabler for #2, not standalone), Poster Sprite (enabler for #2/#7).

---

## Top 5 — detail

### 1. Zero-Install Dependency Bootstrap
**One-liner:** First-run and settings screen detect `yt-dlp`/`ffmpeg`, then download pinned builds into the app's data directory with one click.
**Why selected:** Missing dependencies are the biggest silent activation killer for a tool whose whole promise is "zero friction". Also removes README setup friction and support load.
**Key assumptions to validate:**
- Install abandonment is actually dominated by missing tools (instrument first-run check results).
- Users accept an in-app binary download (trust, antivirus, corporate networks).
- Pinned builds stay compatible across Windows/Linux/macOS and app updates.

### 2. Smart Paste Preview
**One-liner:** Pasting a Kick URL instantly shows thumbnail, title, channel, duration, and quality options before the user commits.
**Why selected:** Reuses `extract.rs` + `probe.rs`; converts a blind action into a confident one, and makes slicing decisions (quality/trim) natural. Strong visible differentiator vs. CLI scripts.
**Key assumptions to validate:**
- Metadata can be resolved reliably and fast enough (<2s typical) for subscriber-only/hidden VODs.
- Preview increases completed downloads rather than adding a step users skip.
- Thumbnail licensing/display is acceptable.

### 3. Multi-URL Batch Tray
**One-liner:** Accept multiple URLs at once and manage them as a queue with per-item progress and controls.
**Why selected:** Directly increases downloads per session and makes 5KD useful for archiving a channel's backlog; builds on existing single-download pipeline.
**Key assumptions to validate:**
- Users actually have multi-VOD intents (clip compilations, backlog archiving).
- Sequential processing is acceptable for v1; concurrency can come later.
- Queue persistence and failure isolation are expectations, not nice-to-haves.

### 4. Resumable / Crash-Safe Downloads
**One-liner:** Interrupted downloads resume from where they stopped instead of restarting from zero.
**Why selected:** Aligns with the "deterministic, reliable progress" principle; long VODs make restarts painful and are a common churn trigger.
**Key assumptions to validate:**
- Failures/cancels are frequent enough to matter (measure restart rate).
- Segment-level resume is feasible across `yt-dlp` and native HLS paths.
- Partial-file cleanup and resume UX can stay simple (one "Resume" button).

### 5. Channel Auto-Archive
**One-liner:** Follow channels and auto-download new VODs/clips while the app runs, with a per-channel quality/format policy.
**Why selected:** Highest differentiation and the strongest retention loop — turns a one-off utility into a habit. No server needed if polling happens client-side.
**Key assumptions to validate:**
- Users want ongoing archiving, not just one-off downloads.
- Client-side polling frequency stays within Kick's terms and rate limits.
- Notification + storage-growth concerns can be handled with caps and clear controls.

---

## Suggested next experiments (cheap first)

1. **Instrument activation:** log first-run tool-check outcome and first-download success/failure reason (privacy-safe, local only).
2. **Fake-door test** for Channel Auto-Archive in the UI to measure interest before building it.
3. **Prototype Smart Paste Preview** with one real VOD + one clip + one hidden VOD; time resolution and note failure modes.
4. **Interview 5 users** who cancelled a long download to confirm the resume hypothesis.
5. **Spike** dependency bootstrap on Windows and Linux; verify checksum verification and rollback on failure.
