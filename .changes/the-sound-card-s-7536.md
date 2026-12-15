---
"sound-card" = "none"
"system-clock" = "none"
---

The sound card's output and input callbacks and the system clock are held to allocating nothing; the input callback's body is now `capture`, the same code in a function a test can run.
