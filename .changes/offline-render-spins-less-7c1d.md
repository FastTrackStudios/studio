---
"plugin-sandbox" = "patch"
"graph-engine" = "patch"
"dsp-core" = "patch"
"studio-engine" = "patch"
---

An offline render with plug-ins in the sandbox is up to 2.4× faster. A block waiting on a sandboxed plug-in now spins for 20 µs and then sleeps until the plug-in's process says it's done, instead of holding a core the whole time. Offline, the graph's workers watch 5 µs for their next job before parking, down from 50. The audio thread's loudness meters read each 100 ms rather than after every block. The Coco mix's whole song on airlock: 1,131 s down to 471 s at 256-frame blocks, and 306 s down to 184 s at 1024. On Voyager, with every plug-in running, 426 s down to 274 s at 1024. The sound is unchanged.
