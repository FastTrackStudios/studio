---
"audio-item" = "patch"
"automation" = "patch"
"editing-engine" = "patch"
"item" = "minor"
"item-editing" = "patch"
"project" = "patch"
"session-text" = "patch"
"slicing-dsp" = "patch"
"studio-engine" = "patch"
"timeline-view-model" = "patch"
---

Drum edits lose nothing they were given: a slice keeps the volume, pan, mute and pitch ride of the item it is cut from when that ride counts beats, and the volume of the take it was cut from. Hits, comp analysis and a groove read from another track are heard in the take or comp that plays, before the edit lanes are set up as well as after. A recording that plays backwards is trimmed, split and comped with its sound staying where it was
