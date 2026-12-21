# keyflow

**Shipped app: Keyflow, the charts.** The package is `keyflow-app` and the binary `keyflow`. Desktop, phone (feature `phone`) and web come from this one crate; its screens are `features/music/chord-charts/keyflow-pages`.

| Target | File | Wiring |
|---|---|---|
| Desktop | `src/desktop.rs` | `desktop-assembly` |
| Browser | `src/web.rs` | `web-assembly` |

- Desktop: `just keyflow-dev <folder>` runs it hot-patched; `keyflow do <action>` drives the running window.
- Web, while working: `just keyflow-serve [port]` (`dx serve`, http://localhost:8084).
- Web, the site: `just web-app-keyflow` builds it; `node tests/web/keyflow-check.mjs <the built public folder or a URL> [shots folder]` opens it in headless Chrome at a phone's width (390×844, and turned, 844×390), a tablet's (820×1180) and a desktop's (1440×900), holds each to its arrangement (below), resizes it live, and saves pictures.

**Arrangements** (`keyflow-pages`, `arrangement.rs` and `phone.rs`), chosen from the window's measured width and followed as it changes, never from the platform:

- Under 700 px wide: the engraved chart alone, laid out for the width, under two bars of 40 px buttons (Home and the chart, play, the three panels; the input mode, tempo and key). The palette, Text and Inspector open over the chart one at a time as a bottom sheet (`panel.close`, Escape or the same button closes it), the chart shrinking above it so the selected beat stays in sight; tempo, meter and key are typed in the Inspector.
- 700 px and wider: the family's sidebars, but together never more than 45% of the window (one at most under about 1100 px, narrowed to 40%): the chart keeps the largest share. A panel pressed takes the room of the other.
- In a browser the window is as tall as the visual viewport, so a phone's on-screen keyboard doesn't cover the sheet's text.

**The web build today:** the made-up charts, engraved and editable. Changes last as long as the page: there is no account library, saving or playback yet. What is left before it can be used day to day is the checklist on issue #1598.

Docs: `docs/apps.md` (Keyflow), `features/music/FEATURES.md`, `features/music/INPUT.md`.
