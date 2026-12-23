---
"mixer" = "minor"
"project" = "minor"
"loro-project" = "minor"
"session-text" = "minor"
"mixer-view-model" = "minor"
"mixer-store" = "minor"
"input-select" = "minor"
"recorder" = "minor"
"mixer-view" = "patch"
"timeline-view" = "patch"
"track-manager" = "patch"
"studio-engine" = "patch"
"studio" = "patch"
---

A track keeps the MIDI device it listens to and plays into, not its place in the computer's list: after a replug, or on another machine, it hears the same keyboard, wherever it is listed. The port's id and name are saved beside REAPER's number, and a track whose device isn't there says so ("Missing: Keystation 61") instead of listening to another. Sessions from before open as they did, by the number alone.
