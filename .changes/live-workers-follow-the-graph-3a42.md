---
"graph-engine" = "patch"
---

With Buffer Guard on, the audio thread now runs light live work itself and wakes helpers as the measured load grows.
At 32 frames and below, whole-graph playback starts a track as soon as its inputs are ready, reducing late blocks when microphone filters run together.
