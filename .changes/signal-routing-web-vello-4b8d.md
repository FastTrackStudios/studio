---
"signal-live-view" = "minor"
"block-faces" = "patch"
---

On the web, Signal's routing grid is now drawn by the same Vello painter as the desktop. That includes every block's face (from frame's `LiveSurface::from_text`, fetched from `signal/rig-faces/`), the cables, and pinch, pan and tap. It replaces the DOM stand-in that had no faces or cables. frame moves to `eecf752`.
