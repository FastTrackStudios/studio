---
"studio-engine" = "minor"
"engine" = "minor"
---

An offline render plays in 1024-frame blocks, four times the live block, and sounds the same. That covers Session's renders and listens (the mixdown's copy) and `engine serve --output offline`, unless `--block` names another size. Each block crosses into every sandboxed plug-in's process and back, so fewer blocks mean fewer crossings. The Coco mix's whole song renders in 274 s on Voyager instead of 480 s, and in 184 s on airlock instead of 471 s.
