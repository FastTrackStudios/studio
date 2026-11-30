# project-file

The song's file: new (empty with a form, from a folder of stems, from a REAPER project), open, save, checkpoints (versions forked from the one open), pruning the automatic ones, backups with an integrity check, checking a saved file against the song open, the songs opened lately, and how an open is going.

It is its own feature, not part of `features/project/document/`: that folder is the document and its store; this is about files on this device and versions of them.

## Wiring

Not document state and not synced: the versions are the file's, recent is the app's settings, the open in progress is memory. An implementation (`project-file-store`, to build here) runs `ProjectFile::apply`, then the disk work through `session-history`. The action table gets `project_file` (new_session, open_session, save_session, checkpoint_session, backup_session, prune_checkpoints (Destroys), check_saved_session (Reads)) and `project_file_read` (list_versions, list_recent, get_opening, get_song_file). Full detail: `features/project/WIRING-remaining.md`.
