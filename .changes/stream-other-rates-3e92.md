---
"media-store" = "minor"
---

A long WAV at another rate than the engine's (44.1 kHz in a 48 kHz session) streams as it plays, resampled as it's read by the same resampler and chunks `load` uses, so it plays sample for sample what decoding it whole gave, without decoding it whole on the open.
