---
"signal-live-view" = "minor"
"signal-pages" = "minor"
"key-bindings" = "minor"
"studio" = "patch"
"headless-window" = "minor"
"signal-app" = "minor"
"signal-assembly" = "none"
---

Signal has keys, held in Studio's key bindings (each a binding that runs a call, `signal.undo`…, in the context `signal`): Undo ⌘Z / Ctrl+Z, Redo ⇧⌘Z / Ctrl+Shift+Z or Ctrl+Y, a new preset ⌘N, Duplicate ⌘D, a new stack ⌥⌘N, Perform ⌘1, Build ⌘2, Chart ⌥1, Routing ⌥2, Browser ⌥3 or ⌘B, Arrangement ⌥4, the progress bar ⌘P. Tooltips say them. The player's own (`keys.json` in Signal's home, a key-bindings profile) replace a command's defaults. `key_bindings::Chord::from_key` reads a key as Studio does (Studio's `keys::chord` now calls it); `signal shot --key ctrl+2` presses one (`Headless::press`).
