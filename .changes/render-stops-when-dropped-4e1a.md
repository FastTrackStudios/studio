---
"studio-engine" = "patch"
"engine" = "patch"
---

An offline render stops when its request is dropped (`engine render --seconds n` killed, the connection closed), at the next second or so, rather than running the song on unheard: the next song opened, sought and played starts where it was sought.
