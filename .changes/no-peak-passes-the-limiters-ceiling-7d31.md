---
"dynamics-dsp" = "minor"
"limiter" = "patch"
"limiter-engine" = "minor"
"session" = "minor"
"signal" = "minor"
---

The limiter's True Peak switch now holds: no peak passes the ceiling, not even between the samples, where it used to let up to a few dB through. Songs that use the switch (it starts switched on) export slightly differently: their highest peaks are lower. It now looks 47 samples ahead (about 1 ms at 48 kHz), which Session lines up with the other tracks. An envelope on the switch itself no longer turns it. With True Peak off, nothing changes and the limiter adds no delay
