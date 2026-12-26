---
"timeline-view-model" = "patch"
"project" = "patch"
"editing" = "minor"
"editing-engine" = "patch"
"slicing-dsp" = "patch"
"actions" = "minor"
---

Comping a kit that is already quantized. A take swiped, clicked or swapped in over a quantized kit is heard there and the quantized edit stays everywhere else, on every mic: the gesture starts a new comp from the edit instead of going back to the comp the edit was cut from. The same for a comp made items and edited since. A mic without the take keeps what it plays and no longer leaves the others behind (`LanesDiffer` is gone). Finding hits or quantizing then takes the swiped or punched stretch into the edit: its own strokes are found and moved with the rest, and what was marked of the take before it is forgotten (`forget_events`). Bars pasted over others in a quantized kit stay as they were laid when the kit is quantized again or a stroke beside them is moved, and are named in the report. Hits checked on a take go when another take is comped there and the hits are found again. Best comp and seam trims hear and comp the mics in folders inside the kit's.
