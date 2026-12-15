---
"signal-performance" = "minor"
"signal-performance-store" = "minor"
"signal-performance-fake" = "minor"
"signal-live-view" = "minor"
"signal-assembly" = "none"
---

The Browser combines profiles: a tap on another profile in Profiles lists its patches by stack, and the one picked goes into a stack of the profile loaded or a new stack named and coloured as its own, as one undoable edit, played at once. `ProfileEdit::NewStack` takes the patch it starts with (`from`, an empty one unless said), and `RigFiles::load_profile` reads another profile by name.
