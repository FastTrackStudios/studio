---
"project-to-rpp" = "minor"
---

A project written as a REAPER project keeps its sends: each receive as an `AUXRECV` line on the track it goes into, with its tap, level, pan, mute, mono, polarity, channels and MIDI, followed by its volume, pan and mute envelopes, and each hardware output as an `HWOUT` line. Read, written and read again, they are the same sends on the same envelopes. A send REAPER's lines can't hold (an odd run of channels above one, a hardware output in mono or carrying MIDI) and a hardware output's envelope are listed as not written.
