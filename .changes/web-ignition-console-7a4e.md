---
"ignition-engine" = "minor"
"stage-web" = "minor"
"launcher-view" = "minor"
"studio-web" = "minor"
---

Ignition on the web is the desktop's: a laptop-wide page lays out the Console beside the stage with the transport and the song's progress under it (`ArrangementBar`), and the Console's busk drives the stage page's lighting engine (`{drives}` posted to its frame, `IgnitionEngine::drive_from_page`). In a browser the Console's timers wait on `setTimeout` (futures-timer's `wasm-bindgen`), since std's clock panics there.
