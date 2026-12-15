---
"web-carrier" = "minor"
"signal-assembly" = "minor"
---

A web page can control a native rig. `web-carrier` is a carrier over one WebSocket, plus a gateway that joins a relay with the pass the page brings. It keeps the carrier contract's promises, tested through a real gateway. Signal as a Remote device runs that gateway on 127.0.0.1 (the rig link's port plus one), and a page's Load with no profile of its own plays the device's library profile.
