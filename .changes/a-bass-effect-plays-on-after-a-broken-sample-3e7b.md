---
"bass-channel-engine" = "patch"
"bass-enhancer-engine" = "patch"
"session" = "patch"
"signal" = "patch"
---

The bass channel and the bass enhancer no longer go silent for good after one broken sample (not a number, infinite or far too large). They take it as one sample of silence and play on, as the other effects do. Every other sound comes through bit for bit
