---
"studio" = "minor"
"studio-engine" = "minor"
"session" = "minor"
---

An edit sent by a script or an agent is no longer answered "refused" when it was made and the disk was only slow to take it. It answers as done, with `not_on_disk` beside the answer saying so, and the script goes on. While the disk is behind, further edits don't each wait for it. `project_file.save_session` still waits until everything is written.
