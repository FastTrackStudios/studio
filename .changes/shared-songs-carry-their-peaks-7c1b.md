---
"media" = "minor"
"peak-store" = "minor"
"streaming-store" = "patch"
"media-streaming" = "patch"
"studio-engine" = "patch"
---

A song folder prepared to share has its peaks in it again (`Media/Peaks/<name>.sessionpeaks`), so its waveforms draw before its audio arrives, whether or not it is the open session. `peaks_made` counts the files written; peaks that couldn't be written are said to have failed.
