---
"project-to-rpp" = "minor"
---

A JS effect's slider envelopes are written back to REAPER with the effect (#1127), after its slider block and before its `WAK` line, as REAPER keeps them. Each keeps the slider's range from REAPER's header, and its points are in the slider's own units again (decibels for a volume). REAPER renders a project written this way the same as its own, to the sample. An envelope drawn in Session on a JS slider, with no range read with it, is still listed as not written: its range is the script's.
