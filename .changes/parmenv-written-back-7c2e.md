---
"rpp-to-project" = "patch"
"project-to-rpp" = "minor"
"automation" = "minor"
---

An effect parameter's envelope from REAPER is read in the parameter's own units and written back with its effect (#1127). REAPER's `<PARMENV>` header gives the parameter's range and default, and its points are in the parameter's units: an Audio Unit's cutoff in hertz, a CLAP's level from -1 to 1. Session now reads the points as 0 to 1 over that range, where before it took the range's bottom as a mode and divided by its top. The range is kept on the envelope (`range` in the session's text). Writing back to REAPER puts each envelope after its VST3, VST2, CLAP or Audio Unit with the same header and its points in the parameter's units again. REAPER renders a project written this way the same as its own, to the sample.
