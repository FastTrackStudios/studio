---
"effect-chains" = "patch"
"mixer-view-model" = "patch"
"project" = "patch"
"studio-engine" = "patch"
"loro-project" = "patch"
"studio-mcp" = "patch"
---

A preset loaded over effects with automation on them loads, and one undo brings both back; before, the load could be refused. A layer's preset put in another layer of the same chain leaves the first one's effects their automation. An effect replaced by another no longer leaves its automation driving the new one's knobs (the slot's own bypass automation stays). An effect or a whole chain you copy, from its list or by dragging with Alt, brings its automation with it. Reloading the same preset on a different track keeps that track’s automation. When two people copy effects at once, each copy keeps its own curves.
