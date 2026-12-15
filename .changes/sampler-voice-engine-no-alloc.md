---
"sampler-dsp" = "patch"
"sampler-bank" = "none"
---

The sampler's voice engine no longer allocates or frees on the audio thread on a real library: notes, CC dynamics, legato prefires, keyswitches, the pedal and voices ending. Ids and layer labels are fixed-capacity names, scratch and pitch shifters are prepared at load, and loop analysis reaches its worker through a ring made at load. The output is bit for bit as before. `sampler-bank`'s seven allocation tests run instead of being ignored.
