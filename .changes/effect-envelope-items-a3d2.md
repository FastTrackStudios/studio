---
"rpp" = "patch"
"rpp-to-project" = "minor"
"project-to-rpp" = "minor"
---

An automation item on an effect's parameter envelope now comes in from REAPER and goes back out to it (#1127). The import puts the item on the parameter's envelope; it used to only note it. The export writes it as the envelope's `POOLEDENVINST` line inside its `<PARMENV>`, and numbers it along with every other item in the project. REAPER renders a project written this way the same as its own file, to the sample.

`rpp` fixes: the typed writer now writes the project's `<POOLEDENV>` pools (it used to drop them), and a pool's points are written to ten places, as REAPER writes them. Six places changed a value REAPER had saved.
