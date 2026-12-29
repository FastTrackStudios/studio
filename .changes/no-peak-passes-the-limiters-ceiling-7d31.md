---
"dynamics-dsp" = "minor"
"limiter" = "patch"
"limiter-engine" = "minor"
"session" = "minor"
"signal" = "minor"
---

The limiter's True Peak switch now holds: no peak passes the ceiling, not even between the samples, where it used to let up to a few dB through. Songs that use the switch (it starts switched on) export slightly differently: their highest peaks are lower. With the switch off, the limiter sounds exactly as before.

With the switch on, the limiter now looks 47 samples ahead (about 1 ms at 48 kHz). In a song, also one made before this change, the other tracks wait for it, so everything still lines up to the sample. In a live rig that 1 ms is added to what you hear, and Signal's round trip now counts it: it used to leave out what the patch holds back. An envelope on the switch itself no longer turns it
