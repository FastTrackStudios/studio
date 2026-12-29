---
"automation" = "minor"
"automation-conformance" = "patch"
"actions" = "minor"
"project" = "patch"
"timeline-view-model" = "minor"
"timeline-view" = "minor"
"studio" = "minor"
"session" = "minor"
---

A stretch of an automation curve is repaired in the arrangement. Select a time range and drag the curve inside it: all of it goes up or down with the hand, wherever on it you take hold (a point with room around it still moves alone), and with Ctrl+Shift its moves get smaller or bigger. A right click on the lane has the rest: raise or lower in steps, smaller or bigger moves, smooth, fewer points, a straight line, select its points, and copy it to the cursor or to every other section of the same name (a chorus to the next chorus, as far into it as the selection is). The curve outside the range stays as it was, and each is one undo. `automation.smooth_span` is new for scripts and agents. Trimming the same range again no longer leaves extra points at its ends.

With the automation lanes hidden, a ride brings out its own lane only, and the list of modes opens at the click wherever the track is in the window. Riding a fader in the mixer scrolls the arrangement to its lane, and a bus that isn't in the arrangement comes into it with its ride, in the same undo.
