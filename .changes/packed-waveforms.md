---
"media" = "patch"
"peak-store" = "patch"
"studio" = "patch"
"timeline-view" = "patch"
---

Keep imported waveform peaks at their original precision in memory. Readers can use PeakPairs::get or iter for the same floating-point values as before. The file and network formats stay the same.
