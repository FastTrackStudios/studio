---
"item" = "minor"
"audio-item-player" = "patch"
"rpp-to-project" = "patch"
---

An item's fades play their shape as REAPER does (fast start, slow start and end, and its steep form; measured from REAPER's renders), not a straight line: `item::fade_level` takes each fade's frames and shape (`FadeFrames`). An opened REAPER project no longer notes a fade shape as unplayed.
