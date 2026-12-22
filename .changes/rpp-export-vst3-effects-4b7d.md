---
"project-to-rpp" = "minor"
---

A project written as a REAPER project keeps its tracks' VST3 effects, alongside JS effects. Each VST3 is written by its class id, with no file and no number, which REAPER doesn't need to find it, and its component's and controller's state go in REAPER's chunk on a stereo pair of pins. A project REAPER saved with a Pro-Q 4, read and written back, renders in REAPER sample for sample as REAPER's own file does.
