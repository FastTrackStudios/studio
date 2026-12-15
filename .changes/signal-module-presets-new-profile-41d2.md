---
"signal-performance" = "minor"
"signal-performance-store" = "minor"
"signal-performance-fake" = "minor"
"signal-live-view" = "minor"
"signal-pages" = "minor"
---

Build keeps module presets and makes profiles. A module's menu saves the module as the patch has it as a preset (the patch's blocks its slots hold, in `presets/modules/<module>/`, captures kept portable), and renames or deletes the one it plays (deleted ones kept aside); its presets to load follow. The profile's menu makes a new profile from the Worship rig, empty (the layout, one stack, one empty patch) or as a copy of this one, kept beside it under its own name (`RigFiles::create_profile`, never over the one playing) and loaded at once as the rig chooser loads one.
