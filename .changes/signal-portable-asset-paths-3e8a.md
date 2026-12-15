---
"signal-performance-store" = "minor"
---

A Signal profile keeps its captures and IRs relative to Signal's home (or as `~/…` under the user's home, such as the NAM library), so a profile synced from another machine plays there. A profile saved by an earlier build, with absolute paths in another machine's home, is re-rooted to this machine's home when it is read.
