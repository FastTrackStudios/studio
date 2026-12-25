---
"socket-carrier" = "patch"
"session-history" = "patch"
"project-file" = "patch"
"project-export" = "patch"
"media-finding" = "patch"
"media-store" = "patch"
"media" = "patch"
"media-bay" = "patch"
"studio-engine" = "patch"
"studio" = "patch"
"actions" = "patch"
---

Session: a song's folder duplicated while the song is open opens as a song of its own. Before, opening the copy joined the original, and what you changed went into the original.

Exporting a REAPER project again no longer goes over one you have changed in REAPER since: the new export is written beside it, as "Song (Studio) 2", and an export you haven't changed is still written over. An export that can't be written, as on a full disk, leaves the last one whole.

A `.session` file kept in another song's folder is no longer opened as that song: Session says to move it into a folder of its own. A copy is no longer saved into a song's folder, where it couldn't be opened; saved as `Song v2/Song v2.session`, its folder is made for it.

A missing audio file is no longer replaced by another of the same name and length: two that fit equally well are compared by what they hold, and if they differ the file is left missing for you to choose.

An older copy of a song put back in its folder, while Session has the song open or ready, opens as it was: the newer song is no longer merged into it, and is kept beside it as `<name>.session.replaced`. A new song given the name of one whose folder you renamed while it was open starts empty.

A recording you rename in the media bay can still be played by an undo to before the rename, and a new recording is never given its old name, or that of a file put aside as unused.
