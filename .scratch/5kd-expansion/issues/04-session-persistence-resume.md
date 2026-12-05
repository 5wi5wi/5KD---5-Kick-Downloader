# 04: Session persistence and crash resume

**What to build:** Persist queued, interrupted, and recent terminal jobs under the app data root. Restore them on launch. Interrupted jobs auto-resume by default by reusing the same output path so yt-dlp continues its partial files, and progress is reconciled from disk. Cancel removes partial data; crash keeps it.

**Blocked by:** 03.

**Status:** done

- [x] Queue and recent archive survive restart.
- [x] Interrupted jobs restore and auto-resume with partial files.
- [x] Auto-resume can be disabled.
- [x] Cancel cleans partial data; crash does not.
