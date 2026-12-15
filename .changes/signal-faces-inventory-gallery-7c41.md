---
"signal-app" = "none"
"signal-live-view" = "none"
---

Signal's block inventory and faces gallery: `docs/signal/blocks.md` (and `blocks.json`) lists every block kind and algorithm, the face each wears, its size tiers and which parameters its controls reach, written by `apps/signal/tests/blocks.rs` from the contracts so it can't drift; `docs/signal/face-gaps.txt` lists every gap, and the test is red on a new one or a fixed one still listed. `just signal-faces-gallery` draws `docs/signal/faces/<kind>.png`, every algorithm's face as the FX row draws it on desktop, iPad, iPhone landscape and iPhone portrait.
