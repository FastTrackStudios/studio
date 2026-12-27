---
"studio" = "patch"
---

In a headless Session kept running for commands, receiving an edit at the engine no longer holds up the window's next tick. Scripted windows still receive on their own clock.
