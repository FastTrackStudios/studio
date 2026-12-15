---
"deterministic" = "minor"
"session-app" = "none"
"signal-app" = "none"
"ignition" = "none"
---

`deterministic::Journey`: a person's first run recorded step by step on a `ManualClock` and held to a `Budget` (`step`, `todo`, `done`, `report`, `finish`). Session, Signal and Ignition each get their one `tests/integration.rs` with their first-run journey (`docs/onboarding/`), ignored, every step a `todo` naming its gap; Keyflow's two journeys (rehearsal charts, band member following the chart) sit in `apps/keyflow/tests/`, excluded from the workspace until `apps/keyflow` is a crate. `just test-onboarding` runs the journeys and prints each one's line, `just test-integration` every integration test.
