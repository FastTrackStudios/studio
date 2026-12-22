---
"project-to-rpp" = "minor"
---

A project written as a REAPER project keeps its tracks' CLAP, Audio Unit and VST2 effects, alongside JS effects and VST3s. Each is written the way REAPER finds it: a CLAP by its id, with its stream in `<STATE>`; an Audio Unit by its name, with the lines REAPER wrote; a VST2 by its file, with its chunk. A project REAPER saved with one of each, read and written back, renders in REAPER sample for sample as REAPER's own file does.
