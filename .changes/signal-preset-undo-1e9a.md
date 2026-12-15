---
"signal-live-view" = "minor"
---

Undo and redo in Build cover the preset files too: a block or module preset saved (new, or over one), renamed or deleted is undone and redone in the order it was done among the profile's edits. The history is one list of steps (`history::Step`: the profile as it was, or a preset file as it was), each undone by its inverse; a deleted preset comes back as it was kept.
