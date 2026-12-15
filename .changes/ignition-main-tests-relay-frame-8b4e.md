---
"device-link" = "patch"
"launcher-dev" = "none"
---

The device relay takes frames up to 8 MiB: a desktop Ignition's answer had passed 1 MiB, so the relay dropped it right after it linked ("offline, last heard 0 s ago"). launcher-dev's phone link test expects AUTO off by default, as #1189 made it.
