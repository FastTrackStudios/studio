---
"signal-live-view" = "patch"
---

`just signal-dev` serves Signal's desktop window under dx with Rust hot-patching (`docs/dev/hot-patch.md`, "Signal"). On Linux, `just serve` now gives the window its run-time libraries, and Signal is built with dx's native renderer. Signal now opens on Routing; the chart is one press away.
