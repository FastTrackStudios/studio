---
"mixer" = "minor"
"session-text" = "minor"
"rpp-to-project" = "patch"
"old-session" = "patch"
"recorder" = "minor"
"device-input" = "minor"
"mixer-view-model" = "minor"
"timeline-view" = "minor"
"project-graph" = "patch"
"studio" = "patch"
"studio-engine" = "patch"
"studio-web-engine" = "patch"
---

A track can record a stereo pair: `mixer::Input::Stereo { channel }` (that input on the left, the next on the right), written `@stereo(n)` in a session and read from REAPER's `I_RECINPUT & 1024`. The recorder writes the pair as one two-channel file, monitoring hears it left and right, and an armed track's input list offers the pairs (1/2, 3/4…).
