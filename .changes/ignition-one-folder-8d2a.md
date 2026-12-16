---
"ignition" = "minor"
"studio-web" = "patch"
---

Ignition is one crate on every platform: `apps/ignition-web` folded into `apps/ignition`, whose `main` launches Studio's library as Ignition natively and studio-web's shell as Ignition in a browser, with one Dioxus.toml. `dx serve --platform web` and `--platform desktop` both run from `apps/ignition`; `just web-serve-ignition` serves the web page hot-reloaded (port 8082), the web build is `just web-app-ignition` (output `target/dx/ignition/release/web/public`).
