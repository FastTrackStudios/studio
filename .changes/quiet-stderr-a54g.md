---
"telemetry" = "patch"
"studio" = "patch"
"session-app" = "patch"
"signal-app" = "patch"
"ignition" = "patch"
---

Session, Signal, Ignition and Studio no longer print a line for every small step they finish: an open window wrote 70 KB a second and more to the system's log, gigabytes in a day. What happens is still printed (info and above); with `RUST_LOG` set, the steps are too. What's sent to the collector and written after a crash is unchanged.
