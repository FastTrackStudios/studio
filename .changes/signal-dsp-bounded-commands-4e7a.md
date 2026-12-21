---
"signal-dsp" = "patch"
---

A block applies only the commands queued when it began. A controller sending parameter changes as fast as it could kept the queue from emptying, so one block went on as long as the sending did (in debug builds: signal-engine's slot test ran 739 s on a loaded runner). What arrives meanwhile is applied by the next block.
