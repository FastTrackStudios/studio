---
"comping" = "minor"
"editing-engine" = "minor"
"timeline-view-model" = "minor"
"studio-mcp" = "patch"
---

The best comp can be made in a comp of its own. `comp_analysis.propose_best_comp {auto: true}` proposes a new comp named "Auto" ("Auto 2" and so on when that name is taken). It starts as a copy of the comp that plays (with a lane playing, that lane over the track's items), takes the best take of each phrase, and is chosen. The comp that played is never changed, so it's there to go back to. The track panel's best-comp button now asks for this. Without `auto` the proposal goes into the playing comp, as before. `Comping::unused_comp_name` gives the first free name.
