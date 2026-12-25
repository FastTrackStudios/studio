---
"tempo-map" = "minor"
"chart" = "minor"
"keyflow-lang" = "minor"
"notation-view" = "minor"
"keyflow-pages" = "minor"
"studio" = "patch"
---

Keyflow writes a position as Session's clock does: `4.2.25` is bar 4, beat 2, a
quarter of the way through it. The palette, the phone's keys, the status line
and the inspector all say it so, each bar in its own meter and a pickup as
bar 0. A screen reader still hears it in words. Session and Keyflow use one
function for it (`BarPosition`'s own text, in `tempo-map`).
