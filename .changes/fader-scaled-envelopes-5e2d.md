---
"curve" = "minor"
"automation" = "minor"
"item" = "minor"
"strip-fader" = "minor"
"audio-item-player" = "minor"
"session-text" = "minor"
"rpp" = "minor"
"rpp-to-project" = "patch"
"studio-engine" = "patch"
---

A volume envelope can be joined along the fader, as REAPER's are by default (`VOLTYPE 1`), not only in amplitude: `curve::Scaling` (with REAPER's fader curve, `fader_gain` and `gain_fader`, measured to 4e-9 of `ScaleToEnvelopeMode`), `Envelope::scaling`, saved as `scaling fader`, set with `SetEnvelopeScaling`. A fader-scaled track, trim, send, item or take volume envelope plays along the fader; an opened REAPER project's envelopes keep their scaling, so a fade to −12 dB is at −5.6 dB halfway as REAPER plays it, not −4.1 dB.
