---
"group" = "minor"
"value-drag" = "minor"
"mixer-view-model" = "minor"
"mixer-store" = "minor"
"mixer-view" = "minor"
"timeline-view-model" = "minor"
"timeline-view" = "patch"
"app-frame" = "patch"
"studio" = "minor"
---

A strip's group moves with it (#906). A fader, a pan or a width dragged in the mixer, a value typed there, a button pressed there or in the track panel, and the keys that solo, mute and arm the selected tracks all move the tracks that follow the one they're on, in one step to undo; the followers' faders are drawn moving as the drag goes. Until now only `grouped.gang` did, which no screen sent. Hold Alt to move one strip without its group (`drag.adjust_alone` on `mixer.fader` and `mixer.pan` in the mouse map, so it can be bound elsewhere). A group pushed into the top of the faders stops together, the balance between its faders kept, where each used to stop on its own. Escape in the middle of a drag puts the faders back; one stayed drawn where the pointer had been.
