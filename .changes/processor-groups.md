---
"eq-dsp" = "patch"
"eq-engine" = "patch"
"comp-engine" = "patch"
"effect-slot" = "patch"
---

Prepared the parametric EQ and Clean compressor for processing several tracks together during render ahead. Ordinary playback and export keep their current schedule.

Silent stereo EQ bands can also skip a block once another zero sample leaves every filter state unchanged. Resonant tails and control ramps continue to run.
