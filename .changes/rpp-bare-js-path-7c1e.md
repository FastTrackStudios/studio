---
"rpp" = "patch"
---

A JS effect whose path REAPER writes bare (`<JS midi/drumtrigger ""`) is read by its path: it used to come back nameless, and opening the project left it out as a format no host loads.
