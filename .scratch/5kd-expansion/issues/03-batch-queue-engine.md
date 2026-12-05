# 03: Batch queue engine

**What to build:** Turn the immediate-download path into a queue with one-at-a-time scheduling. Adding URLs creates queued items, supports multiple URLs and dedupe, and exposes per-item start plus bulk start and cancel. Each item snapshots its quality, container, trim, and output folder. Queued items show title, status, and progress.

**Blocked by:** 01.

**Status:** done

- [x] Multiple URLs add as separate queued items.
- [x] Duplicate URLs are ignored.
- [x] One download runs at a time and the next starts automatically.
- [x] Individual and bulk start/cancel work without starting duplicates.
