---
"reference-compare" = "minor"
"mixer" = "minor"
"mixer-view-model" = "minor"
"mixer-view" = "minor"
"strip-meter" = "minor"
"actions" = "minor"
"studio-engine" = "minor"
"studio" = "minor"
---

The mixer shows the master: its strip, with its inserts, fader, pan and automation, stands at the right of the tracks'. Beside it is its loudness: integrated, momentary, short-term and true peak, and the song's loudness drawn along its length as it's heard; a double click measures afresh (`mixer_view.reset_loudness`). In a song with a reference (a track or folder named Reference), Mix and Ref switch between the two from the same place, the reference past the master's effects and brought to the mix's loudness over the parts heard. For agents: `reference.hear_reference`, `reference.swap`, `reference.match`, `reference.set_level` and `reference.choose`.
