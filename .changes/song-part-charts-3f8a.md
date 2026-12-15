---
"song" = "minor"
"setlist-files" = "minor"
"part-charts" = "minor"
"old-signal-import" = "none"
---

A song has part charts beside its master rhythm chart: `parts` in the `.song` file, each for one seat of the lineup (`{seat sax, chart "Know Me - Alto.kf", written eb, instead true}`), in its instrument's transposition (concert, B♭, E♭, F) and given as well as the master chart or instead of it. The new library `part-charts` says which charts a musician gets for a set and in what key: the master rhythm chart in the set's key, plus the part charts of the seats they play on each song (songs-only positions and hand-overs honoured), written keys spelled with the fewest accidentals.
