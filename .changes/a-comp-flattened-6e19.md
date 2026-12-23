---
"key-bindings" = "minor"
"actions" = "minor"
"timeline-view-model" = "minor"
---

Flatten a comp (#865): `command.flatten_comp` makes the comp playing on each selected track into plain items on a lane of its own (`C1`, `C2`…), its crossfades the items' fades, and plays that lane. It sounds the same, to the sample; the comp and its takes stay, to go back to. One step to undo. It has no key of its own; bind one in the Action List.
