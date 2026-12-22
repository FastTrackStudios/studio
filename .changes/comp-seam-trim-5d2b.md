---
"comping" = "minor"
"editing-engine" = "minor"
"actions" = "minor"
---

`comp_analysis.trim_seam {at, before_ms}` trims a take switch so its downbeat sounds once. At the comp's seam nearest `at`, it finds the first attack in either take, then ends the take before and starts the take after `before_ms` (3 by default) ahead of it, with crossfades that long, on every track of the group. Nothing else in the comp moves. Like the other comp analyses, it proposes ordinary comping actions for the caller to apply as one undo step.
