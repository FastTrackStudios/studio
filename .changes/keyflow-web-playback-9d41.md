---
"keyflow-pages" = "minor"
"keyflow-drive" = "minor"
---

Keyflow plays in a browser: Play (the round button on a phone, the transport or Space on a desktop) plays the chart on the piano and the song's reference recording along with it, with the mix between them, the playhead following on the page, and an edit while playing heard without a restart. It is the desktop's own chain in an AudioWorklet. Nothing of it is fetched before the first Play; the piano (14 MB) is then kept by the browser. The chart waits for the piano, so its first bars aren't lost. A recording that is missing or can't be read is named in the status line and the piano plays on; Play tries it again.
