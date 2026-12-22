# keyflow

**Shipped app: Keyflow, the charts.** The package is `keyflow-app` and the binary `keyflow`. Desktop, phone (feature `phone`) and web come from this one crate; its screens are `features/music/chord-charts/keyflow-pages`.

| Target | File | Wiring |
|---|---|---|
| Desktop | `src/desktop.rs` | `desktop-assembly` |
| Browser | `src/web.rs` | `web-assembly` |

- Desktop: `just keyflow-dev <folder>` runs it hot-patched; `keyflow do <action>` drives the running window.
- Web, while working: `just keyflow-serve` (`dx serve`, http://localhost:8084).
- Web, the site: `just web-app-keyflow` builds it; `node tests/web/keyflow-check.mjs <the built public folder or a URL> [shots folder]` opens it in headless Chrome at desktop and phone widths and saves a picture of each.

**The web build today:** the signed-in account's charts, engraved and edited, kept as songs on Drive. Home lists the songs (each read when it is opened), New chart makes `Studio/Songs/<Title>/<Title>.session` (a name taken gets a number), and edits are written by themselves a moment after the last change, over the version read; the status line says Saving, Saved or Not saved and why, and leaving with changes not kept warns. A song changed elsewhere meanwhile is merged when the two changes don't overlap, else this page's version is kept as a second song, `<Title> (your changes)`, and the page says so. Nobody signed in, no `config.json`, or `?fixture`: the made-up charts, said to be examples, no network. **Import** (Home, beside New chart, or files dropped on Home): `.kf`, ChordPro (`.cho .crd .chopro .chordpro .pro`) and MusicXML (`.musicxml .xml .mxl`) become songs the same way, saved by themselves; one file opens, several are listed on Home with how many came in, which didn't and why, and what each file had that a chart can't hold (`features/music/chord-charts/keyflow-import`; each format's losses are in its module's docs). Signed out, Import says that signing in keeps charts, and the page opens on Home. Playback and the phone layout are what's left of the checklist on issue #1598.

- The rules (list, read, make, save, merge, copy) are `features/music/chord-charts/keyflow-drive`, run over `drive-access-fake` in its tests; `web-assembly` hands them to the window (`keyflow_pages::supply`).
- Browser check against a throwaway Drive node: `node tests/web/keyflow-check.mjs <public dir>` runs it when `drive-node` and `drive` are on the path (it makes a chart, edits it, reloads, and sees the edit).

Docs: `docs/apps.md` (Keyflow), `features/music/FEATURES.md`, `features/music/INPUT.md`.
