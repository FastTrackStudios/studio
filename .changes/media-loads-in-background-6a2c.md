---
"media" = "minor"
"media-store" = "minor"
"audio-item-player" = "minor"
"studio-engine" = "minor"
---

A file held whole (a short WAV, FLAC, MP3, AIFF) is loaded on the store's loading threads, never on the thread opening the session: its item is silent until it's in, then plays (the engine follows again when a load ends), and an offline render waits for loads still going, as it waits for plug-ins. A load stays open, its media stage working, until its media is in. `MediaStore` gains `load_later`, `on_loaded`, `loads_pending`, `loads_ended` and `wait_loaded`.
