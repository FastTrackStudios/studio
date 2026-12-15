---
"audio-item-player" = "patch"
---

An item playing at its own speed reads its media as REAPER does: the media's frame against the timeline's is its offset less its position, rounded once. Rounding the position and the offset apart read a frame late or early whenever both fell between frames (the slip-edited drums of an opened REAPER project).
