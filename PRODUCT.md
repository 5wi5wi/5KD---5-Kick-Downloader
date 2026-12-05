# Product

<!-- impeccable:product-schema 1 -->

## Platform

adaptive

## Stack

Native Rust desktop application using `eframe` / `egui`, with `yt-dlp` and `ffmpeg` / `ffprobe` for media processing and streaming pipelines.

## Users

Casual stream viewers and fans wanting quick, reliable offline playback of their favorite Kick.com broadcasts and clips on their personal desktop machines.

## Product Purpose

5KD (5wi's Kick Downloader) provides a standalone, high-performance desktop interface to easily download Kick VODs, clips, and live streams with zero friction. Success means a reliable, responsive, and clear download experience that doesn't require terminal expertise or complex script configuration.

## Positioning

High-speed extraction (including automatic reconstruction of subscriber-only / hidden VOD streams via thumbnail session segments), combined with frame-accurate real-time progress and lossless time slicing (`-ss` / `-to`) without downloading the entire broadcast.

## Operating Context

Desktop operating systems (Windows, Linux, macOS). Works directly with Kick URLs (`kick.com/{channel}/videos/{uuid}`, clips, and raw `.m3u8` links), orchestrating background `yt-dlp` and `ffmpeg` processes with live process controls (pause, resume, cancel) and output directory persistence.

## Capabilities and Constraints

- Integrated Kick VOD & Clip API extraction (v1, v2 UUIDv7 hex matching, subscriber-only CDN reconstruction).
- Custom time slicing with start (`-ss`) and end (`-to`) timestamps.
- Resolution selection (Source 1080p60 down to 360p / Audio only) and container selection (`.MKV`, `.MP4`, `.TS`).
- Frame- and duration-based progress reporting with 1-decimal percentage accuracy and live speed readouts.
- In-app auto-updater via GitHub Releases.
- Requires system `yt-dlp` and `ffmpeg` binaries.

## Brand Commitments

- Brand Name: 5KD (5wi's Kick Downloader).
- Core visual signature: Geometric `#00E701` Kick green accent against pure black (`#000000`) and dark slate (`#0D0E10` / `#15171A`) surfaces.
- High contrast, dark-mode native desktop aesthetics adhering to 60-30-10 discipline.

## Evidence on Hand

- Native Rust code base (`src/main.rs`, `src/ui/`, `src/extract.rs`, `src/probe.rs`).
- Working Inno Setup installer script (`installer.iss`) and multi-platform build scripts (`build_release.bat`, GitHub CI).
- Geometric vector icon assets at `public/assets/5kd-icon.svg`.

## Product Principles

1. **Instant Clarity & Low Friction**: Users should be able to paste a URL and download immediately without navigating complex sub-menus.
2. **Deterministic Progress**: Show real duration, exact frame counters, and reliable percentage progress rather than indeterminate spinners.
3. **Streamlined Desktop Utility**: Low CPU/memory footprint, fast frame times, and responsive process control (pause/resume/cancel) at all times.
4. **Resilient Stream Resolution**: Transparently handle Kick API variations and CDN fallbacks without failing silently.

## Accessibility & Inclusion

- Dynamic UI zoom scaling (`100%`–`150%`) with high contrast text (`#F4F6F8` on `#0D0E10`) for optimal readability across varied display DPIs and monitors.
