---
"studio-engine" = "patch"
"session-history" = "patch"
"plugin-host" = "patch"
"vst3-host" = "patch"
---

A VST2 played by its VST3 opens again as its window left it: it went back to its defaults, and so did an undo in it. A preset or a sample chosen in an open VST3's window is kept, and stays with its song when a set moves on to the next. An envelope removed or switched off on a plug-in puts the parameter back to its own value: it stayed where the envelope had left it. A preset loaded into a plug-in no longer moves a parameter an envelope holds. A plug-in that refuses its saved state is named in the log.
