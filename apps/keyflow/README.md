# keyflow

**Shipped app: Keyflow, the charts.** The package is `keyflow-app` and the binary `keyflow`. Desktop, phone (feature `phone`) and web come from this one crate; its screens are `features/music/chord-charts/keyflow-pages`.

| Target | File | Wiring |
|---|---|---|
| Desktop | `src/desktop.rs` | `desktop-assembly` |
| Browser | `src/web.rs` | `web-assembly` |

- Desktop: `just keyflow-dev <folder>` runs it hot-patched; `keyflow do <action>` drives the running window.
- Web, while working: `just keyflow-serve [port]` (`dx serve`, http://localhost:8084).
- Web, the site: `just web-app-keyflow` builds it; `node tests/web/keyflow-check.mjs <the built public folder or a URL> [shots folder]` opens it in headless Chrome at a phone's size (390×844, and turned, 844×390), a tablet's (820×1180) and a desktop's (1440×900), holds each to its arrangement (below), resizes it live, and saves pictures (about a minute).

**Arrangements** (`keyflow-pages`: `arrangement.rs` decides, `navigation.rs` says what the phone's foot and top bar are, `phone.rs`, `home.rs` and `window.rs` draw), chosen from the window's measured size and followed as it changes, never from the platform. One rule says which, `arrangement::form_factor`, and it is handed to the shell as its form, so the two never disagree:

- **Phone**: under 600 px wide (the shell's own threshold), or a phone held sideways (under 560 px tall and under 1000 wide). It is the shell's phone form and opens on Home (unless a chart is handed in): the charts as a list (title, tempo, meter, bars, key chip); a tap opens one.
  - The foot is the shell's: a floating pill of Home, Chart, Palette, Text and Info (the open sheet's tab lit; the same tab again, or Chart, returns to the bare chart); the round button is New chart on Home and Play or Stop on a chart (none where there is no sound to play: the browser, today); the transport shows over the pill while playing.
  - The top bar is the shell's compact one: back to Home, the chart's title, Undo and Redo.
  - Palette, Text and Info open over the chart one at a time as a sheet in the shell's look, with its handle (pulled between its medium and large detents, or pushed down to close). The shell's own sheet is modal (a scrim over the foot and the chart), and a palette press must show on the selected beat above it, so this one stands in the page: the chart stays undimmed and tappable above it, its selected beat scrolled into sight. The input mode (Text, Note, Duration) is in the Palette's sheet; tempo, meter and key in Info's.
- **Docked**, 600 px and wider: the family's sidebars, but together never more than 45% of the window (one at most under about 1100 px, narrowed to 40%): the chart keeps the largest share. A panel pressed takes the room of the other. No foot.
- In a browser the window is as tall as the visual viewport, so a phone's on-screen keyboard doesn't cover the sheet's text.

**The web build today:** the signed-in account's charts, engraved and edited, kept as songs on Drive. Home lists the songs (each read when it is opened), New chart makes `Studio/Songs/<Title>/<Title>.session` (a name taken gets a number), and edits are written by themselves a moment after the last change, over the version read; the status line says Saving, Saved or Not saved and why, and leaving with changes not kept warns. A song changed elsewhere meanwhile is merged when the two changes don't overlap, else this page's version is kept as a second song, `<Title> (your changes)`, and the page says so. Nobody signed in, no `config.json`, or `?fixture`: the made-up charts, said to be examples, no network. **Import** (Home, beside New chart, or files dropped on Home): `.kf`, ChordPro (`.cho .crd .chopro .chordpro .pro`) and MusicXML (`.musicxml .xml .mxl`) become songs the same way, saved by themselves; one file opens, several are listed on Home with how many came in, which didn't and why, and what each file had that a chart can't hold (`features/music/chord-charts/keyflow-import`; each format's losses are in its module's docs). Signed out, Import says that signing in keeps charts, and the page opens on Home. Playback is what's left of the checklist on issue #1598.

- The rules (list, read, make, save, merge, copy) are `features/music/chord-charts/keyflow-drive`, run over `drive-access-fake` in its tests; `web-assembly` hands them to the window (`keyflow_pages::supply`).
- Browser check against a throwaway Drive node: `node tests/web/keyflow-check.mjs <public dir>` runs it when `drive-node` and `drive` are on the path (it makes a chart, edits it, reloads, and sees the edit).

**Editing in a browser:**

- **Tempo and meter** of a song are set in Info (a phone) or the control bar's display (a desktop), as one undo step, saved and reloaded. They go through the song's own actions (`SetSongTempo`, `SetSongSignature`), and the song's sections, markers and chart items are laid again on the same bars (`keyflow-pages/src/retime.rs`). Where that could move recorded material it is refused, and the reason said: an item that isn't the chart's own (a clip, something Session placed against its bars; Session asks each whether to follow or stay, and this page doesn't ask), markers or regions the chart didn't make, a second tempo or meter point, or a meter the written bars don't fit. A chart alone (not a song) takes them in its header.
- **Keys.** Ctrl or ⌘ with T, N and W (and with Shift) are the browser's: a page can't take them in Chrome and Firefox, and Safari is no different as far as is known. Keyflow's Ctrl+T (Text input) and Ctrl+N (New chart) have second keys in a browser, **Alt+Shift+T** and **Alt+Shift+N**, and Ctrl+1, 2 and 3 (Home, Chart, Triplet; a browser may keep these as tab keys) have **Alt+Shift+1, 2 and 3**. In a browser the help sheet, the tooltips and the palette's search show those, with a note why; on the desktop nothing changes. The shell's Ctrl+W and Ctrl+Shift+T (close and reopen a tab) have no Keyflow action and are left to the browser. Every other key Keyflow handles is taken with `preventDefault` when it runs an action, so the browser never also acts on it (Ctrl+Z, Y, K, L, E, D, U, B, I; `'`, `/` and the rest). Not a browser's but the system's, and so never reaching a page on some desktops: Ctrl+Alt+T (the Text space; a terminal on GNOME and KDE) and Ctrl+Alt+↑/↓ (workspaces).
- **Typing** on a chart of 24 bars or more reaches the page once it pauses, so the Text panel never waits for the engraving (PERF.md, "Keyflow typing").
- The browser check covers all of it: tempo and meter changed, saved, reloaded, undone and redone, a meter refused with its reason, and each key above taken, in the page as it opens and with the chart pressed.

Docs: `docs/apps.md` (Keyflow), `features/music/FEATURES.md`, `features/music/INPUT.md`.
