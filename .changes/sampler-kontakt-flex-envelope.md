---
"sampler-dsp" = "minor"
---

An articulation's `amp_env` can run by Kontakt's flexible envelope stage law at its control rate (`amp_env_law kontakt`) in place of the fitted shape, with routes onto its points' levels and times (`amp_env_points`). The fitted law stays the default; the CS generators emit the switch with `KONTAKT_FLEX=1`.
