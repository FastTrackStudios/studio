---
"signal-live" = "minor"
"signal-assembly" = "minor"
"actions" = "minor"
"studio-mcp" = "minor"
---

Agents can script a song's overrides with `signal_live.song_override`. It can `list` them, `set` a value, turn a block on or off with `bypass`, `revert` a parameter, a block or a whole scene, and choose the song's base `profile`. Each change applies song-wide, or to one scene given by its patch name or id. Changes are kept in `cues.json`, just as the FX row keeps them.
