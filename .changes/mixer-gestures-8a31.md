---
"routing" = "minor"
"mixer-view-model" = "minor"
"mixer-view" = "patch"
"mixer-store" = "patch"
"timeline-view-model" = "patch"
"studio-engine" = "minor"
"studio" = "minor"
---

A fader under volume automation shows what is heard and moves from there: nudging it no longer turns the envelope's value into the strip's own level, and in a group with some strips written and some not, each keeps its move. A click on a fader is no edit, and pressing or lifting Shift in a drag goes on from where it is. A track's output is told from an effect's send beside it, so changing it never deletes the reverb's send (`routing.set_send_output` says which send it is); a bus deleted puts its tracks back on their folder or the master. A preset loaded in a window is undone there. The effects list no longer copies every plug-in's state for every track it offers.
