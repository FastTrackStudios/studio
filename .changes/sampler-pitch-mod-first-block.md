---
"sampler-dsp" = "patch"
---

A voice whose articulation modulates pitch (`pitch_modulated`) reads its first Kontakt block through the pitch-mod kernel, as Kontakt does, which keeps its sub-frame offset for the voice's life. The MOJO generator emits the flag.
