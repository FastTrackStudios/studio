---
"mixer-view-model" = "minor"
"mixer-view" = "minor"
"components" = "patch"
---

The mixer strip's sends section opens its sends (#904): each with its level, pan, mute and where it's taken (after the fader, before it, before the effects), and Remove; a new send to any other track, or onto its channels 3 and 4 to key a sidechain there; and what the track receives, changed from that end too. A track that would feed back is dim and says so before it's picked, by the routing's own rule. Each choice is one `routing.*` action. Pressing the section did nothing until now.
