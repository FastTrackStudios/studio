---
"studio-engine" = "patch"
"graph-engine" = "minor"
---

Keep timeline updates and loop wraps in flight through long compensation delays at small buffer sizes. Audio health and performance report the cumulative number of lost timeline events as `timeline_drops`.
