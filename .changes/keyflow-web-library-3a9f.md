---
"keyflow-app" = "minor"
"keyflow-web-assembly" = "minor"
"keyflow-pages" = "minor"
"keyflow-drive" = "minor"
"drive-walk" = "minor"
"web-page" = "minor"
"studio-web" = "patch"
---

Keyflow on the web opens the signed-in account's charts: Home lists its songs (read when one is opened), a new chart is made as a song, `Studio/Songs/<Title>/<Title>.session`, and edits are saved by themselves, over the version read. The status line says Saving, Saved or Not saved and why; leaving with changes not kept warns. A song changed elsewhere meanwhile is merged when the changes don't overlap, else the page's version is kept as a second song. Not signed in, the made-up charts are shown as examples, with a Sign in button. The folder walk and the page's `config.json` move out of Studio's page into `drive-walk` and `web-page`, which both pages use.
