---
"effect-library-folder" = "patch"
"plugin-input" = "patch"
"preset-browser" = "patch"
"light-show" = "patch"
"library-bundle" = "patch"
"show-import" = "patch"
"signal-support" = "patch"
"stage-3d" = "patch"
"studio-engine" = "patch"
"engine" = "patch"
---

A full disk no longer empties what was being saved: your own light effects and looks, a venue's patch, focus points and beams, a rig's settings, a setlist's follow table, a plug-in's keys and a saved preset stay as they were when the new version can't be written.

A venue's file that can't be read just then is never taken for a missing one and written over.

An app update never takes a bundled song that can't be read just then (a locked phone) for a missing one, and so never replaces your copy of it.

The engine no longer sends its address and device name with its metrics.

An old Studio song that can't be brought in whole is refused before its files are moved.

An app update leaves your edits to a song or setlist the app came with, unless the update changed that one too. Camera views and a plug-in's keys that can't be read are kept beside the new ones instead of being written over.
