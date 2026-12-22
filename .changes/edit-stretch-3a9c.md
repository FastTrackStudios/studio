---
"editing-engine" = "minor"
"editing" = "minor"
"placement-dsp" = "minor"
---

`edit.stretch` (old `HITS_STRETCH`) moves an event by stretching instead of slipping. Moved later, the slice before it is drawn out over the gap, its attack kept as it was, where a place fills that gap with the recording's own audio. Moved earlier, the slice before just ends sooner. The stroke after stays where it played. A slice drawn slower than 0.1× is refused. The placement's gap fill gains the mode for it (`Fill::stretch_only`). It used to answer "not yet": the audio item player now plays any rate.
