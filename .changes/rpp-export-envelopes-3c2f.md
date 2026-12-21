---
"project-to-rpp" = "minor"
"rpp" = "patch"
---

A project written as a REAPER project keeps its track envelopes: volume, pan and width before and after the effects, mute, trim and any kept by REAPER's name, with each point's shape and bezier tension, the envelope's bypass, arm, lane and default shape, the track's automation mode, and the automation items with their pools. Read, written and read again, they are the same envelopes. A send's, an effect's, an item's or the master's envelope is listed as not written yet. The `rpp` writer now writes `VOLTYPE 1` for a fader-scaled volume envelope.
