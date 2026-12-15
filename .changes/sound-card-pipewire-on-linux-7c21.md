---
"sound-card" = "minor"
"signal-desktop-assembly" = "patch"
---

On Linux, Signal and Studio see every PipeWire device (an interface's whole channel set, patchbay's buses), with ALSA as the fallback. A setup's interface name matches any case with spaces ignored ("Galaxy32" finds "Galaxy 32"), and a named input prefers the device that captures, not an output's monitor of the same name.
