---
"routing-matrix" = "minor"
"mixer-view-model" = "minor"
"key-bindings" = "minor"
"actions" = "minor"
"studio" = "minor"
---

The routing matrix (#904), REAPER's: View > Routing Matrix (`command.toggle_routing_matrix`) opens every track against where sound goes: the master, folders, buses, and with "Every track" any track. Press an empty cell to send there; press a send for its level, pan, mute, where it's taken, or to take it off; press a track's folder to switch it. A cell that would feed back is marked before it's pressed. Each gesture is one `routing.*` action.
