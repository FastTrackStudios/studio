---
"studio" = "minor"
"agent-socket" = "minor"
"ignition" = "patch"
---

`just ignition-pages-gallery`: Ignition's main pages, the live page first, at desktop (1440×900, 1920×1080), iPad (1194×834, 1366×1024) and iPhone (844×390, 390×844) sizes at 2 pixels a point, on the made-up library, into docs/ignition/pages/ with a README index. `studio gallery` takes `--sizes Name:WxH,…`, `--density`, `--readme` and a press per page; `studio look --density 2` draws a retina picture from the window's state (headless-window's `Headless::scaled`).
