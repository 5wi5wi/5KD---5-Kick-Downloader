# 05: Channel auto-archive

**What to build:** Follow Kick channels client-side. Persist followed channels and a seen-id set, poll at an interval, seed on first poll, detect new VODs and clips, and enqueue them through the batch queue using current quality and container settings. Add a Channels tab with follow, remove, enable/disable, last-checked, and Check now.

**Blocked by:** 01, 03, 04.

**Status:** done

- [x] Followed channels and seen ids survive restart.
- [x] First poll seeds without enqueueing the back catalogue.
- [x] Later polls enqueue only new VODs and clips.
- [x] Failures are isolated per channel and retried next cycle.
- [x] Channels UI uses the existing dark neon-green style.
