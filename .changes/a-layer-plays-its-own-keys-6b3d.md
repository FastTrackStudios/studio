---
"signal" = "minor"
"signal-engine" = "minor"
"signal-dsp" = "minor"
"action-surface" = "patch"
---

A layer of a signal chain can play only some keys, strengths or one MIDI channel, fade in and out at the ends of its range, sound in another octave, and leave the pedal or the wheel to the others (`set_layer_notes`). Changed while it is played, a key held goes on and ends at the pitch it started with. A chain that sets none of it sounds exactly as before.
