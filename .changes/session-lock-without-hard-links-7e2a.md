---
"socket-carrier" = "patch"
---

A session folder on a file system without hard links (a FUSE mount such as Drive's) can be opened and made: its lock is created only if absent and written at once, where a hard link is refused. Before, **New** in Session did nothing when the songs folder was on Drive.
