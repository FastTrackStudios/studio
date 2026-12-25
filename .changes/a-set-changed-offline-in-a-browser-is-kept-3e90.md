---
"studio-web" = "minor"
"studio-web-assembly" = "patch"
"setlist-drive" = "minor"
"drive-access" = "patch"
"kept-drive-access" = "patch"
"keyflow-web-assembly" = "patch"
---

A setlist changed in a browser with no connection is kept in that browser and written once Drive is reached, in Session, Signal, Ignition and FastTrackStudio as in Keyflow: the page tries again by itself, and one closed before then leaves its changes to the next.
