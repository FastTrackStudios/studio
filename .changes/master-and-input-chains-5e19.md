---
"rpp" = "patch"
"rpp-to-project" = "minor"
"project-to-rpp" = "minor"
---

The master's effects and a track's input effects now go back out to REAPER (#1127). The master's chain is written as the project's `<MASTERFXLIST>`, with `MASTER_FX` for its switch. A track's input chain is written as its `<FXCHAIN_REC>`, and the import now carries it as the track's input chain. Both keep their effects' states and their parameters' envelopes. REAPER renders a project written this way the same as its own file, to the sample, and reads each chain's parameters and envelope points the same.

`rpp` fixes: an `<FXCHAIN_REC>` no longer replaces the track's own `<FXCHAIN>` when it is read, and the typed writer now writes the master's `<MASTERFXLIST>` (it used to drop it).
