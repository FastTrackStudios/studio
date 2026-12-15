---
"sampler-dsp" = "patch"
---

Smaller Kontakt edge cases. A Kontakt AHDSR forms its stage step counts in f32: a 290 ms stage is 435 steps, where it was 434. An EQ band's gain goes through Kontakt's fused knob round trip. A test now pins the DFD rule for a script's start offset.
