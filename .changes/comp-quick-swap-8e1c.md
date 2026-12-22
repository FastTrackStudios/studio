---
"comping" = "minor"
"key-bindings" = "minor"
"timeline-view-model" = "minor"
"actions" = "minor"
---

Quick-swap for comps. `comping.swap_comp_area {comp, index, back}` takes an area from the next lane down, or the one above when `back` is set, wrapping past either end. The area keeps its edges and crossfades. It is refused with `nothing_to_swap_to` when the owner has only one lane. `command.swap_comp_area`, bound to Alt+Down and Alt+Up, does this on every selected track for the area of its active comp under the edit cursor, as one undo step.
