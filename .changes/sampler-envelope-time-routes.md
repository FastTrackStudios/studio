---
"sampler-dsp" = "minor"
---

A Kontakt AHDSR's attack and release can be scaled by a controller or the velocity (`amp_ahdsr.routes`), as Kontakt does it: the route scales the stage's knob from its whole steps in f32, and the release is read again at the key-up. CSSS Violin I's 10 s release with CC81 at 85 plays 596 ms, not 6.69 s. The MOJO generator emits the routes; specs without them play as before.
