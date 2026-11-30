---
"daw-standalone" = "minor"
"stretch-windowed" = "minor"
---

Added stretch-windowed, WDL's simple windowed pitch shifter ported to Rust as a stretch-abi engine: cheap and of low latency (12 stems slowed: 0.9% of real time against the phase vocoder's 9.5%). The engine links it in; no stretch mode selects it yet
