---
"project-graph" = "patch"
"studio-engine" = "patch"
---

Listening into or out of an effect counts its place as the chain shows it: an unloaded effect keeps its place and passes the sound on. Before, the unloaded ones were left out, so place 3 could be the fourth effect. A place past the chain's end is refused and says where the chain ends; it was a silent file.
