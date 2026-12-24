---
"rpp" = "minor"
"rpp-to-project" = "minor"
---

A parameter REAPER modulates (an LFO, audio control or a link to another parameter) is now listed when a project opens, by the parameter and what drives it (#1127). It plays at its own value until modulation routes come (#1124); before this it was dropped without a word. `rpp` reads each `<PROGRAMENV>` block into the effect's `modulations` and writes it back as REAPER wrote it. Before, the reader stopped at the first `<PROGRAMENV>`, so the lines after it in the effect (its `WAK`, and any `<PARMENV>` written after it) were lost.
