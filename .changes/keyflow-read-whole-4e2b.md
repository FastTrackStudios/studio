---
"keyflow-lang" = "patch"
"chord-chart" = "patch"
"chart-apply" = "patch"
"chart-editing" = "patch"
"chart-midi" = "patch"
"keyflow-export" = "patch"
"keyflow-import" = "patch"
"keyflow-app" = "patch"
---

Keyflow reads a chart's text whole: a letter from any language or a non-breaking space no longer stops the editor, a count too big to be meant is refused, and the first line under a title, a tempo such as `4.=72`, `VS: F | G`, dynamics beside a melody and a tempo off the beat are kept. Third endings play, a melody's chords and scale degrees sound, and MIDI and MusicXML files carry the right tempo in 6/8, ties for each note, and tuplets of any ratio. A chart is saved beside the old file and then put in its place, quitting waits for a save under way, and a save that fails says so.
