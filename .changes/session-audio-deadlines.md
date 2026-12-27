---
"studio-engine" = "patch"
"media-store" = "patch"
---

Let Play and a live seek move the destination's audio ahead of later reads during Session startup. A full render still waits for every track. Reuse the waveform request list across edits that keep the same items.
