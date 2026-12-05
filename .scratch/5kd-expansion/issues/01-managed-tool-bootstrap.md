# 01: Managed tool bootstrap

**What to build:** On launch, resolve `yt-dlp`, `ffmpeg`, and `ffprobe` from the app-managed bin directory or system PATH. When missing, download pinned per-platform binaries with visible progress, verify them, and expose Retry on failure. Route every shell-out through the resolver.

**Blocked by:** None (can start immediately).

**Status:** done

- [x] Managed binaries resolve before PATH and survive app restart.
- [x] Missing tools download with per-tool progress and verification.
- [x] A corrupt download fails visibly and can be retried.
- [x] Download, probe, frame preview, and metadata fallback all use resolved paths.
