# 02: Smart paste preview polish

**What to build:** Cache preview metadata by normalized URL so a repeat paste renders immediately. When the selected quality changes while a preview is ready, recompute estimated size from cached variants without refetching. Preserve the existing debounce, request gating, metadata panel, and trim preview.

**Blocked by:** None (can start immediately).

**Status:** done

- [x] Re-pasting the same URL renders from cache without network work.
- [x] Changing quality updates estimated size immediately.
- [x] Existing preview and trim behavior is unchanged.
