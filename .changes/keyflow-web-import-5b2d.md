---
"keyflow-import" = "minor"
"keyflow-pages" = "minor"
"keyflow-drive" = "minor"
"keyflow-lang" = "minor"
"keyflow-web-assembly" = "minor"
---

Keyflow's existing charts open in it: Home has an Import beside New chart, and files dropped on Home do the same. A `.kf`, a ChordPro file (`.cho .crd .chopro .chordpro .pro`) or a MusicXML score (`.musicxml .xml .mxl`) becomes a song in the account's library exactly as New chart makes one (`Studio/Songs/<Title>/<Title>.session`, a name taken gets a number, never an overwrite), saved by itself. One file opens; several stay on Home, which says how many came in, which didn't and why, and for each chart what its file had that a chart has no place for (a ChordPro file's rhythm, capo and diagrams; a MusicXML score's other parts, lyrics and ornaments), in plain words. A file that doesn't read, is too big or is damaged changes nothing and says why. Not signed in, Import says that signing in keeps charts, and the page opens on Home (where Sign in is) instead of an example chart; `?fixture` still opens on a chart. The new library `keyflow-import` reads the three formats from bytes (a `.mxl` is unzipped with limits, never trusting its headers); `keyflow-lang`'s MusicXML reader gains `import_bytes`/`import_xml` and refuses what would overflow it (nesting, size); a song made from a `.kf` keeps its tempo and is checked against the file by `keyflow_drive::what_changed`.
