---
"rpp-to-project" = "patch"
"strip-fader" = "minor"
"studio-engine" = "patch"
---

A track's and the master's trim volume envelope plays: REAPER writes it as `VOLENV3`, which opened as an unplayed envelope kept by name, and the engine never played the trim volume. The fader's `volume_pre_fx` lane, which no track used, is now `trim`: a volume that multiplies whatever the automation mode.
