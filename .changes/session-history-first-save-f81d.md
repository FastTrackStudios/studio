---
"project" = "patch"
"session-history" = "patch"
---

Session creates a song’s history tables and records their version in one disk transaction on first save. Opening a newer history file leaves its tables alone.

Saving an imported song to a new folder keeps its media connected even when a cut retained a take without its lane.
