---
"signal-app" = "minor"
---

Signal on the web is now `apps/signal` itself: one crate and one `Dioxus.toml` for the desktop, the phone and the web. `dx serve --platform web` runs from `apps/signal`, and `just signal-serve` serves it live with hot reload on :8081. `apps/signal-web-app` is gone, and `just web-app-signal` now builds into `target/dx/signal/release/web/public`.
