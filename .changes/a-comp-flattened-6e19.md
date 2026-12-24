---
"key-bindings" = "minor"
"actions" = "minor"
"timeline-view-model" = "minor"
"audio-item" = "patch"
---

Flatten a comp (#865): `command.flatten_comp` makes the comp playing on each selected track into plain items on a lane of its own (`C1`, `C2`…), its crossfades the items' fades, and plays that lane. It sounds the same, to the sample; the comp and its takes stay, to go back to. One step to undo. It has no key of its own; bind one in the Action List. A comp over a take with stretch markers now plays each piece with its markers where they were; every piece after the first had them at the wrong place.
