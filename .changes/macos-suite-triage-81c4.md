---
"sampler-bank" = "patch"
"sampler-dsp" = "patch"
"headless-window" = "patch"
---

On macOS the sampler's audio thread no longer allocates on its first `try_lock` (std's pthread mutex is made on first lock; each is now locked once at load). The headless window sends AppKit's Backspace binding on macOS, as a real window does, so a text field there deletes. Tests that waited on nothing now wait for the plug-in scan; a Linux-only test (`/proc`) runs on Linux only; `known-failures.txt` lines may name their one platform.
