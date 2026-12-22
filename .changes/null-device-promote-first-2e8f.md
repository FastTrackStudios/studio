---
"null-device" = "patch"
---

The null device's clock thread asks for real-time scheduling before its start hook runs, not after. On Linux without the right to it, asking allocates (the reason it was refused), and a test watching the audio thread for allocations starts watching in that hook.
