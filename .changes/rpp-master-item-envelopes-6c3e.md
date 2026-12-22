---
"project-to-rpp" = "minor"
"rpp-to-project" = "patch"
"rpp" = "patch"
---

A project written as a REAPER project keeps the master's volume and pan envelopes and its items' volume, pan and mute envelopes, along with the project's pan law and mode. A project REAPER saved, read and written back, now renders in REAPER sample for sample as REAPER's own file does. The import reads the master's envelopes under the names REAPER saves them with (`MASTERVOLENV2`, `MASTERPANENV2`); it used to drop them. The `rpp` writer writes a project's own envelopes back. A track with no `FX` line plays its chain, as REAPER does.
