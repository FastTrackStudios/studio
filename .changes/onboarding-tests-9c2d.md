---
"deterministic" = "minor"
"session-app" = "none"
"signal-app" = "none"
"ignition" = "none"
"fasttrackstudio" = "none"
---

`deterministic::Journey`: a person's first run recorded step by step on a `ManualClock` and held to a `Budget` (`step`, `todo`, `done`, `report`, `finish`). Each app crate gets its one `tests/integration.rs` with its first-run journey (`docs/onboarding/`), ignored, every step a `todo` naming its gap; `just test-onboarding` runs the four and prints each journey's line, `just test-integration` every integration test.
