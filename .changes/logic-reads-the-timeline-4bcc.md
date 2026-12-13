---
"logic" = "minor"
---

The Logic Pro reader decodes the tempo map, the meter map and the markers with the format specification of LogicProFormatWriter (MIT; see the crate NOTICE): logic::timeline, and logic::timemap for ticks to seconds and bars. LogicSession.markers and tempo_events are filled from them.
