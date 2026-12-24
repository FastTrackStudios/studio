---
"dsp-core" = "minor"
"saturation-dsp" = "patch"
"saturation-engine" = "patch"
"reverb-engine" = "patch"
"delay-engine" = "patch"
"eq-engine" = "patch"
"modulation-engine" = "patch"
"unison-engine" = "patch"
"mic-modeling-engine" = "patch"
"drum-trigger-engine" = "patch"
"nam-engine" = "patch"
"amp-sim-engine" = "patch"
---

One sample that isn't a number, is infinite or is far too large no longer silences an effect for good. The saturator, reverb, delay, EQ, modulation, unison, mic modeling, drum trigger, NAM and amp sim take it as one sample of silence and play on. Every other sound comes through bit for bit.
