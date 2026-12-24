---
"routing-matrix" = "minor"
"mixer-view-model" = "minor"
"key-bindings" = "minor"
"actions" = "minor"
"studio" = "minor"
---

The routing matrix (#904), REAPER's: View > Routing Matrix (`command.toggle_routing_matrix`) opens every track against where sound goes: the master, folders, buses, and with "Every track" any track. A press on an empty cell sends there, on a folder switches it, on a send opens its list; a send dragged up or down sets its level. The arrows walk the cells, Enter presses one, + and − move a level a decibel. A cell that would feed back is marked before it's pressed. The names stay in place as the cells scroll, and only those in view are drawn.
