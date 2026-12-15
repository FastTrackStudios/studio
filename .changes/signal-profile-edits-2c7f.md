---
"signal-performance" = "minor"
"signal-live" = "minor"
"signal-live-view" = "minor"
"actions" = "minor"
"signal-assembly" = "none"
---

A profile is built one edit at a time: `ProfileEdit` (rename the profile; make, rename, delete and reorder stacks; make a patch empty, as a copy or from one given, rename, delete, move or copy it between stacks; choose the patch a stack opens on), each with its rule (`Profile::edit`), a refused edit changing nothing and a done one leaving the profile valid. The screen's `Rig::edit_profile` keeps each edit undoable (`undo`, `redo`, 200 deep), and agents have the same edits as `signal_live.profile_edit`, naming stacks and patches by name or id.
