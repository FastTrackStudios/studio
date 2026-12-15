---
"sampler-dsp" = "patch"
---

A script fade on a voice that is already fading, releasing or fading in now continues from the level the voice is at. Before, several fade paths restarted from full level, so the level jumped back up. Every script fade now follows Kontakt's `FadeVoice` law: its first frame is the starting level and its Nth frame is silent.
