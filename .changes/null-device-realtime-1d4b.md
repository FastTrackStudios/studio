---
"null-device" = "patch"
---

The null device's clock thread asks for real-time scheduling as it starts, as a sound card's audio thread gets. It is the engine's audio thread when the output is `Null`, and at normal priority a busy machine could wake it more than a block late. What it was given is `Heard::granted`. Its conformance test still requires zero late blocks when real-time was granted. Where the system refuses, as a CI container does, it requires late blocks to be rare, because a sleep at normal priority on a busy host can overrun one now and then.
