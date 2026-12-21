# keyflow

**Shipped app: Keyflow, the charts.** The package is `keyflow-app` and the binary `keyflow`. Desktop, phone (feature `phone`) and web come from this one crate; its screens are `features/music/chord-charts/keyflow-pages`.

| Target | File | Wiring |
|---|---|---|
| Desktop | `src/desktop.rs` | `desktop-assembly` |
| Browser | `src/web.rs` | `web-assembly` |

- Desktop: `just keyflow-dev <folder>` runs it hot-patched; `keyflow do <action>` drives the running window.
- Web, while working: `just keyflow-serve` (`dx serve`, http://localhost:8084).
- Web, the site: `just web-app-keyflow` builds it; `node tests/web/keyflow-check.mjs <the built public folder or a URL> [shots folder]` opens it in headless Chrome at desktop and phone widths and saves a picture of each.

**The web build today:** the made-up charts, engraved and editable. Changes last as long as the page: there is no account library, saving or playback yet. What is left before it can be used day to day is the checklist on issue #1598.

Docs: `docs/apps.md` (Keyflow), `features/music/FEATURES.md`, `features/music/INPUT.md`.
