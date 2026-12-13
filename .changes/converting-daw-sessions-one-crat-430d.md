---
"daw-convert" = "minor"
"daw-convert-ableton" = "minor"
"daw-convert-interchange" = "minor"
"daw-convert-protools" = "minor"
"daw-convert-rpp" = "minor"
---

Converting another DAW's session to REAPER now has one home, features/project/convert: daw-convert picks the source crate by the file's extension, and daw-convert-ableton, daw-convert-protools and daw-convert-interchange (AAF, DAWproject) each map their own format, with what they share (colours, GUIDs, takes on fixed lanes) in daw-convert-rpp. This is project-conversion split by source DAW, moved unchanged, with the same entry points.
