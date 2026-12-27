---
"studio-engine" = "patch"
"graph-engine" = "patch"
---

Buffer Guard no longer mistakes the fade at the start of playback for a seek that could make the first notes jump ahead.

When seeking with little audio ready, keep the old sound available until the new position reaches the output through delay compensation.

Keep the timeline and loop events in flight on long compensated paths even at small device block sizes.
