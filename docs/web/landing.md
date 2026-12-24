# Landing pages for the four domains

> **What is built (owner, 2026-12-24):** "have it always go to the landing page,
> then at /editor or something is where the main app is". `/` on each app's domain
> is that app's landing page, for everyone, with no jump into the app; only an old
> `/` address with a query or fragment the app reads goes on to it, both kept, by a
> line of script in the page (`web/site/src/forward.ts`: a fragment never reaches a
> server). Session, Signal and Ignition are at `/home`, **Keyflow at `/editor`**
> (`/home` opens it too, and the address bar then says `/editor`). The pages are
> **`web/site`**: static, TypeScript and bun, `bun src/build.ts` writes a folder a
> domain (`index.html`, `robots.txt`, `sitemap.xml`, `_site/`), each file with its
> `.br` and `.gz`. An app's bundle carries its page as `landing/` (`just landing-into`,
> part of each `just web-app-…`); the server gives `landing/index.html` for `/` and its
> files under `/_site/` (infra, `modules/services/web-apps.nix`). The apex and `app.fasttrackstudio.app` are as they were.
>
> **Session's, Signal's and Ignition's** are one page (`web/site/src/page.ts`, words in
> `products.ts`), the apex's design; `just landing-shots` takes Ignition's and Signal's
> pictures again. The other bundles carry theirs as Keyflow's does.
>
> **Keyflow's** is the page its old site had: the triangle, and the chart that types
> itself. It loads no engraver: `just keyflow-landing-frames` engraves its charts at
> every letter with the app's own (`notation-view`'s example `landing_frames`) and the
> page plays them back (`web/site/src/keyflow-client.ts`), still when less motion is
> asked for. `tests/web/landing-check.mjs` (`just landing-check`) holds it, the
> addresses, the sign-in and the service worker to this. The app's worker keeps the
> page and the app apart, each by its address.
>
> The rest of this file is the design of 2026-12-11; where they differ, the above is so.

Status: **design for approval, nothing built, nothing deployed.** Branch `web/landing`,
off `apps/integration` (#1163). Comps to look at: `docs/web/landing-comps/`
(open the four `.html` files in a browser; the **COMP** bar at the bottom-left
switches light/dark, signed-out/signed-in and "GitHub unreachable").

| domain | app | landing's job |
|---|---|---|
| `fasttrackstudio.app` | FastTrackStudio, the organizational app | get a band or a client into the family; the one place to download everything |
| `session.fasttrackstudio.app` | Session | full multitracks, mixer, editor, chart and lyrics; the clock the others follow |
| `ignition.fasttrackstudio.app` | Ignition | lighting: busk console, lighting timeline, FX library, an MCP for programming lights |
| `signal.fasttrackstudio.app` | Signal | the rig; loads inside Session like a plugin, or runs on its own machine |

Facts below come from `docs/apps.md`, `docs/devices-and-modes.md`,
`docs/ignition/`, the bundle scripts, and `gh` against
`FastTrackStudios/studio` on 2026-12-11.

## 1. Decisions in three lines

1. **Routing (owner, 2026-12-11):** only the exact path `/` is the landing,
   on every domain, always, signed in or not. **Every other path belongs to
   the web app at the root of the origin**: its home route `/home`, deep
   links (`/s/<org>/<token>`, `/home?setlist=…`), the callback
   `/auth/callback`. Signed-in visitors see **Open app** (to `/home`) where
   signed-out ones see **Sign in**. No automatic redirect away from `/`. The
   landing is static and light (it never loads the app's wasm) and keeps
   its own files under the reserved prefix `/_site/`.
2. **Build:** the pages are Dioxus components rendered to static HTML with
   `dioxus-ssr` at build time (no wasm, no hydration), one shared stylesheet,
   one ~3 KB script for the release links and the signed-in button. Not
   hand-written HTML; not full Dioxus SSG with hydration.
3. **Releases:** links are baked at build time from the latest GitHub
   Release (works with no JavaScript, rebuilt when a release publishes) and
   refreshed in the browser from the GitHub API (cached 10 minutes, falls
   back to the baked links and says so). Matching is by asset *name*, never
   by tag, and falls back to the combined Studio build while per-app
   installers don't exist.

## 2. Routing, in full

The owner's rule: **the landing is only the exact path `/`; everything else
is the app.** No `/app/` prefix.

### Layout of each origin

```text
https://<host>/                     landing (static HTML)             always, signed in or not
https://<host>/_site/…              the landing's own files (css, js, fonts, images, og.png, icons): a reserved prefix
https://<host>/{robots.txt,sitemap.xml}   the landing's two root files
https://<host>/home                 the app's home route (opens on Home, or what the query asks for)
https://<host>/home?setlist=…       the query words the app reads today: setlist, tab, song, mode, lights, org, …
https://<host>/s/<org>/<token>      a share link (exists today: `opening.rs` reads it from the path)
https://<host>/auth/callback        the sign-in's return (as #1165 has it)
https://<host>/config.json, /assets/…, /wasm/…   the app's bundle, exactly as `dx bundle` writes it
https://<host>/stage/…              Ignition's stage page [Ignition only]; /engine/… Session; /signal/… Signal
https://<host>/studio/api/…         Drive's API, proxied as today (a service, not a page)
```

The apex `fasttrackstudio.app` follows the same layout for the FastTrackStudio
web app (`apps/fasttrackstudio`, web first). Studio's own
`next.fasttrackstudio.app/studio/` is untouched.

The rule for the server is two lines: **`/` is the landing; any other path
that isn't a file is the app's `index.html`** (the SPA fallback #1165
already has). `/_site/` is reserved: the app never writes there, and the
landing never writes anywhere else.

### Why this one

- **The landing is a page, not a state.** `/` never depends on a cookie, so
  it can be cached, indexed, shared and linked from the other three
  landings, and a signed-in person can always get back to it (the Apps
  switcher and the logo go to `/`).
- **No prefix to repeat.** Every address the app mints is already the short
  one: `fasttrackstudio.app/s/<org>/<token>`, `…/home?setlist=…`. Nothing
  in the app, the auth config or the issuer changes its base path.
- **The landing stays light.** It is plain HTML + one stylesheet + a 3 KB
  script, and it references nothing under `/assets/` or `/wasm/` (a test
  in `landing-view`, §5). A visitor who only wants the downloads never
  fetches the app's 4–10 MB wasm. "Open app" is an ordinary link: the wasm
  loads when they follow it, not before (no prefetch).
- **Alternatives, rejected:** landing only when signed out, with a
  redirect at `/` (breaks "always reachable", makes `/` uncacheable and a
  crawler sees a redirect); the app at `/app/` (owner: too repetitive, and
  it moves the base path of every app, the auth callback and the isolation
  headers); the landing at `/welcome` with the app at `/` (the domain's
  front door is the least useful page for a first visit).

### The one thing the apps need: a home route

Today the web apps open at `/` and are driven by query words and
`/s/<org>/<token>` (`apps/studio-web/src/opening.rs`); there is no path
router and no `/home`. With `/` taken by the landing, the app needs a home
path. **The plan writes it `/home`** (the app's own word: `Place::Home`);
`/overview` or anything else is one constant, shared by the landing's "Open
app" link and the Caddy shim below. The change in `studio-web`: `launch`
treats any path (other than the share form) as the same page, which it
already does for `/s/…`, and the app's "back to the site" links (logo, Apps
switcher) are plain `<a href="/">` **full navigations**, not router pushes,
because `/` is a different document with different headers.

### What changes elsewhere (for the deploy agent / integrator; nobody here edits it)

Much less than with a prefix. PR #1165 (`web/deploy`) already builds each app
for the root of its origin with callback `/auth/callback`: **that stays**.

| piece | #1165 today | with this rule |
|---|---|---|
| each `apps/*-web/Dioxus.toml`, `Product.base` | root | unchanged |
| `config.json`, fts-auth `drive` client redirect URIs (infra#53), `AUTH_CORS_ORIGINS` | callback `/auth/callback` | unchanged |
| the app's address `/` | the app opens at `/` | the app opens at `/home`; `/` is the landing |
| Caddy | one site root; SPA fallback at `/` | `/` serves the landing (`/_site/index.html`); the SPA fallback is for every other non-file path (§7) |
| COOP/COEP headers | every response | every response **except `/` and `/_site/*`** (the landing needs none, and without COEP it can call `api.github.com` and load fonts and images without CORP) |
| robots | none | `X-Robots-Tag: noindex` on every non-landing response (§8) |
| `tests/web/apps-check.mjs`, `APPS_LIVE` | walks `/` | walks `/home`, plus: `/` is the landing (200, one `<h1>`, no COEP, no `/wasm/` reference), `/s/x/y` and `/home` are the app, `/auth/callback` is the app |

Deployed-but-not-announced links: while #1165 may already serve the app at
`/`, anything saved as `https://<host>/?setlist=…` (or `song`, `mode`,
`lights`, `org`, `tab`, `place`, `share`, `follow`, `realtime`) must keep
working. Caddy, not JavaScript, does it: a request for exactly `/` carrying
any of those query words redirects (302) to `/home` with the query kept.
Remove it a month after the switch. Nothing else needs a shim: `/s/…`,
`/auth/callback` and `/stage/…` are where they were.

### The signed-in "Open app" button

- The landing never reads or sends a token. It only asks *whether one is
  there*: `localStorage["drive:auth"]` exists, or a `drive_token` cookie is
  present (both are written by `web-drive-access::sign_in` on this origin).
- The check runs in a six-line inline script in `<head>`, before first
  paint, setting `html[data-auth]`. The static HTML is the signed-out
  state, so no-JS and crawlers get "Sign in".
- Sign-in is per origin (#1165's note): being signed in at
  `fasttrackstudio.app` does not sign you in at `session.…`; that landing
  shows "Sign in" and the issuer's own session makes it one click. That's
  correct, and worth a line in the help text, not code.
- **Sign in** links to `/home`. If the app doesn't begin the sign-in itself
  when it opens signed out (the made-up-library fallback today), it needs
  `?signin=1` handled in `web-drive-access` (a small change in that crate,
  not here). See the open questions.
- "Open in browser" in the hero reads **Open app** for a signed-in visitor
  (comps show both states).

### A "Try the demo" link (owner, 2026-12-11)

Each of the three app landings (Session, Ignition, Signal) carries a second
button beside "Open in browser" / "Open app": **Try the demo**, an ordinary link
to `/demo` on the same host (a full navigation: it is the app's document, with the
app's headers). `/demo` is a **live sandbox** every visitor shares, no sign-in
(docs/apps.md, "The public demo"); it is noindex (`X-Robots-Tag` on `/demo`; the
landing stays indexable) and is never listed in `sitemap.xml`. The link shows only
when the deploy has a demo: the infra module that writes `config.json`'s `demo`
also gives the placeholder landing its link, and the real landing reads the same
fact (a `<meta name="fts-demo">` the build writes from it, or a HEAD to `/demo/api/sandbox/status`).
The demo's content is the owner's own recital for now: **temporary, to be replaced
before any public launch** (so the landing says nothing of what is in it).

## 3. The four pages

All four share one frame: a thin header (wordmark, **the family switcher**,
the account button), under it **a strip that plays the page as a song** (each
section a segment, the playhead follows the scroll, a tap jumps; the same
section strip every app draws under its transport, so it means something
here), a hero with the app's colour as a field and the product overlapping
it, then alternating split sections, a download block and a footer. No eyebrow
labels, no icon-card grids, no gradient text, one authored motion (sections
rise once as they enter; the strip's playhead), `prefers-reduced-motion`
respected.

The comps' markup is the source of truth for the copy; the strings below are
the same, for review in text.

### 3.1 fasttrackstudio.app

- **Job:** make a band, a music director or a client understand in one
  screen that this is where the plan lives, and get them to download or open
  it. It is also the family's front door and its one downloads page.
- **Audience:** bands and music directors (worship and gigging), the people
  they send mixes to, and the techs of the other three apps arriving to
  download.
- **Hero:** *Plan the set. Prep the gig. Send the mix.* / "FastTrackStudio is
  where your team, your setlists and your clients meet. Session, Ignition and
  Signal pull the set from here, so the whole band plays the same plan." /
  **Download for macOS** (version, Apple silicon, size) · **Open in browser**
  (**Open app** when signed in) · "Also for Linux and iPhone & iPad on
  TestFlight · All releases". Visual: the setlist Overview, desktop and phone.
- **Sections** (the strip's segments: Intro · Plan · Prep · Review · Family ·
  Download):
  1. *One plan everyone reads.* Build the lineup, order the set, assign the
     parts and write the notes once. People see their own part, the band
     sees the order, and the lighting and rig apps read the same set.
     Facts: Teams and roles · Events and lineups · Setlists · Shares.
  2. *Prepare with the song itself.* Every song carries its reference audio,
     played in sync with the chart and the lyrics, with your notes beside it.
     Learn the arrangement before rehearsal, and arrive knowing where the
     bridge lands. (Link: the full multitracks are Session.)
  3. *Send a mix. Get an answer.* Clients listen in the browser, comment at
     the exact moment, and approve a version. You see every note against the
     timeline, then publish the next render for review.
  4. *The other three pull from here.* A hub: FastTrackStudio, with Session
     ("plays the tracks, mixes, edits"), Ignition ("plays the lights"),
     Signal ("plays the rig") linking to their domains.
  5. *Get FastTrackStudio.* The full download matrix (§4), all four apps.
- **Pictures:** the Overview screenshot is real (today's Overview, which
  moves into FastTrackStudio). The gig-prep and review screens are **coded
  design previews, labelled as such**; replace them with real captures when
  `apps/fasttrackstudio` has the screens.

### 3.2 session.fasttrackstudio.app

- **Job:** convince the person who runs playback and mixes the show that
  Session is the full-multitrack app, and that it is the clock the rest
  follow. Send them to download or open it.
- **Audience:** the playback/audio operator, the music director, producers.
- **Hero:** *Every track, on one timeline.* / "Session plays your full
  multitracks, with a mixer, an editor, and the chart and lyrics moving in
  time. It is the clock that Ignition and Signal follow." Visual: the editor
  (regions, markers, tempo, key above seven tracks) and the phone Overview.
- **Sections** (Intro · Timeline · Mixer · Chart · Modes · Family · Get it):
  *An editor that knows the song* (sections, markers, tempo map and key sit
  above the tracks; jump by section; reference or stems) · *A mixer built for
  a set* (faders, mute/solo, routing, an FX slot per channel; Session mixes
  and routes, processing is Signal's job) · *The chart and the lyrics, in
  time* (same code as FastTrackStudio) · *Choose how this device takes
  part* (Control · Synced · Follow · Full, one line each, from
  `docs/devices-and-modes.md`) · *The lights and the rig plug in here*
  (Ignition follows its timeline; Signal loads as an insert or runs on its
  own machine) · *Get Session.*
- **Pictures:** real: editor, mixer, phone Overview. Chart and lyrics: coded
  preview (labelled), same one as the apex.

### 3.3 ignition.fasttrackstudio.app

- **Job:** show a lighting operator or a band's tech that Ignition is a real
  console for live music, not a toy: busk, program against the song,
  library, MCP.
- **Audience:** lighting volunteers and pros, church and venue techs, bands
  who run their own lights, people who program with an assistant.
- **Hero:** *Lights that know the song.* / "Busk from your phone. Program the
  show against the song's own timeline. Let an assistant write the looks
  through the MCP." Visual: the 3D stage lit red and cyan with the song's
  section bar and transport (real), and the phone console.
- **Colour:** amber `#FF8A2B`, from the app's icon and the Console (amber on
  near-black: "amber the only lit colour").
- **Sections** (Intro · Busk · Timeline · Library · MCP · Output · Get it):
  *A desk, shrunk to a phone* (hit/build/fill/groove/ending, an energy
  fader, a focus fader, the progress bar underneath; real phone
  screenshot) · *Program against the timeline* (lights follow the song's own
  sections; a seek shows the show's state at that point, not every hit
  replayed; follows Session, Ableton or its own clock; coded timeline
  preview, labelled) · *A library, not a pile of one-offs* (tagged, named by
  function, versioned; shows name roles, sides and stage points, never a
  venue's fixtures; real FX screenshot) · *Ask for the look* (`ignition mcp`;
  `claude mcp add ignition -- ignition mcp`; one undo step per change; an
  *illustrative* conversation, labelled) · *From the desk to the rig* (desktop
  sends sACN, Art-Net or USB DMX; iPhone/iPad sACN; a browser drives a
  lights machine over the lights link) · *Get Ignition.*

### 3.4 signal.fasttrackstudio.app

- **Job:** show a guitarist, bassist or keys player that Signal is the rig
  and how it changes with the song, and that it plugs into Session.
- **Audience:** performers with a live rig, Session users who want a
  processing chain per track.
- **Hero:** *A rig that changes with the song.* / "Signal holds your profiles,
  patches and macros, and it follows Session live: the song's progress bar
  and chart while it plays, and your patch changes fired at the right
  section or bar." Visual: the ten big switches (real) and the phone's
  Worship Guitar profile.
- **Sections** (Intro · Follows · Switches · Macros · In Session · Browser ·
  Family · Get it): *It follows Session, bar by bar* (owner, 2026-12-11,
  `docs/apps.md` @ 5562979dd: like Ignition, Signal carries the song's
  progress bar and chart, synced to Session's transport, and fires patch
  changes at the right section or bar; the chart is the same crates' as
  Session's and FastTrackStudio's, displayed, not edited; a labelled coded
  preview, no shipped screen yet) · *Switches you can read from the back of the stage* · *Macros under
  your thumb* · *Loads like a plugin* (one processing core, two hostings: a
  Session track insert, or a device of its own; diagram, labelled) · *Try the
  rig in a tab* (Load starts the rig in the page's audio worklet; until then
  the browser is a controller) · the Part-of-FastTrackStudio band · *Get
  Signal.*

## 4. The download matrix

### What exists today (verified 2026-12-11)

`gh release list -R FastTrackStudios/studio` (public repo, no auth needed to
download). Latest: **`studio-v26.11.7`**, 2026-11-29, not a prerelease.

| asset | size | notes |
|---|---|---|
| `Studio-26.11.7-macos-arm64.dmg` | 207 MB | signed, notarized, stapled (`scripts/bundle/macos.sh`) |
| `Studio-26.11.7-linux-x86_64.AppImage` | 198 MB | |
| `studio-web-26.11.7.tar.gz` | 13 MB | the web build; a deploy artifact, not for visitors |
| `SHA256SUMS`, `SHA256SUMS.minisig` | < 1 KB | |
| `release-facts.json` | 81 B | migration facts |

What does **not** exist: a Windows build; an Intel Mac build; any
per-app installer (`Session-…`, `Ignition-…`, `Signal-…`,
`FastTrackStudio-…`); the stapled `.app.zip` (`macos.sh` makes it, it isn't
published); an iOS file (iOS is TestFlight). **Tags changed name**: up to
`v26.11.5`, then `studio-v26.11.6`, `studio-v26.11.7`; so tags are never
parsed.

`macos.sh` already builds a per-app file when run with `APP=session|ignition|signal`
(`Name-<version>-macos-arm64.{dmg,zip}`); the pipeline just doesn't publish
them yet. Asset-name contract the landing relies on, and the release
workflow should follow:

```text
<App>-<version>-<os>-<arch>.<ext>      App ∈ Studio | FastTrackStudio | Session | Ignition | Signal
os ∈ macos | linux | windows           arch ∈ arm64 | x86_64          ext ∈ dmg | AppImage | msi
```

### The rule (one pure function; in the comps as `ftsPick`)

For an app and an OS: the app's own asset if the release has one
(**own**), else the combined Studio asset (**bundled**: shown as "Studio
build · 198 MB", tooltip "Studio is the combined build: it includes Session"),
else **not yet**. Columns: macOS · Linux · iPhone & iPad · Browser.

| cell | today | when each app ships its own file |
|---|---|---|
| macOS / Linux | bundled: the Studio build, for every row | own file, per row |
| iPhone & iPad | **TestFlight** (see open question on the link) | same |
| Browser | Open → `https://<host>/home` | same |
| Windows | not a column; a sentence: "Windows isn't built yet" | add the column |

The hero's primary button follows the visitor's platform: macOS → the dmg,
Linux → the AppImage, iPhone/iPad → TestFlight, anything else → "See
downloads" (and **Open in browser** is always next to it). A browser can't
tell Apple silicon from Intel and only arm64 ships, so the label says
"Apple silicon" and the footnote says so.

### How "latest" is resolved

1. **Build time (always).** `landing` fetches the release list with the
   repo's token in CI, picks the first release that is neither draft nor
   prerelease **and has at least one asset the contract matches** (so a
   release created a minute before its assets upload is skipped, not shown
   as "not yet"), and writes real `href`s, sizes and the date into the
   HTML. No JavaScript is needed and crawlers see the links. A release
   publish triggers a rebuild and redeploy of the four sites.
2. **Browser refresh (enhancement).** The page script calls
   `GET https://api.github.com/repos/FastTrackStudios/studio/releases?per_page=5`
   (CORS is `*`, verified) with `Accept: application/vnd.github+json`,
   applies the same rule, caches the answer in `sessionStorage` for 10
   minutes, and repaints version, date, sizes and links. The comps call
   `/releases/latest` for simplicity; the build should use the list so the
   "has assets" rule holds in both places.
3. **Fallback.** Unauthenticated calls are limited to **60 an hour per IP**
   (an office or a church network shares one). On any non-200 or network
   error the baked links stay and a line says "GitHub didn't answer, so
   these are the last release this page knew. All releases." (comp control:
   "API unreachable").
4. **Always shown:** release notes, `SHA256SUMS` (with the minisign
   signature file), "All releases".

Rejected: `releases/latest/download/<name>` (names carry the version);
client-only (rate limit, flash of empty buttons, nothing for crawlers);
build-only (stale until the next deploy). **Upgrade if the limit bites:** a
timer on the VPS writes `/releases.json` beside the site every five minutes
and the script reads that first.

The rule exists twice (Rust for the build, ~15 lines of JS for the browser).
Both are tested against the same fixture file, a recorded
`releases?per_page=5` response plus hand-made cases (own, bundled, none,
assets missing, draft, prerelease).

## 5. How it's built

**Recommendation: Dioxus components → static HTML with `dioxus-ssr`.**

| option | verdict |
|---|---|
| Plain hand-written HTML (what the comps are) | The comps' header, footer, download block and strip appear four times; the copy would drift; nothing tests it. And the repo's rule is that standard UI is Dioxus + CSS. |
| Dioxus fullstack SSG with hydration | Ships wasm (the apps' are 4–10 MB brotli) to hydrate a page that has no state. Bad first load on a phone, for nothing. |
| **Dioxus + `dioxus-ssr` at build time** | The components are the single source of the frame and the copy, tested like any screen (`render` and assert), output is plain HTML + CSS + a 3 KB script. `dioxus-ssr` is already a workspace dependency (pinned with the other Dioxus 0.8 crates). |

Crates, under `AGENTS.md`'s folders-follow-kinds:

| crate | kind | what |
|---|---|---|
| `features/places/landing/landing-release` | `library` | pure: parse a release list, the pick rule (§4), formatting. Fixture-tested. No network. |
| `features/places/landing/landing-view` | `ui` | the Dioxus components (`Page`, `Hero`, `Split`, `DownloadMatrix`, `SectionStrip`, the previews) and `landing.css`; one typed `Page` value per app holds its copy. Tests render each page and assert: one `<h1>`, the strip's segments match the sections, every link target is well-formed, the matrix has every app, no "lorem"/placeholder strings. |
| `apps/landing` | `app` | `landing build --out dist/` fetches the release, renders the four sites, copies screenshots, fonts, icons, writes `sitemap.xml`, `robots.txt`. Calls `telemetry::setup::init` first like every app. `just landing` runs it. |

Everything else in the style guide's list applies: tests, no sleeps or
network in tests (the release fetch is behind the `landing-release` input).

- **Output layout:** `landing build --out dist/` writes `dist/_site/index.html`
  and every other landing file under `dist/_site/` (`site.css`, `site.js`,
  `fonts/`, `shots/`, `og/`, icons), plus `dist/robots.txt` and
  `dist/sitemap.xml`. Every URL in the HTML is absolute-from-root
  (`/_site/…`), so the page works at `/` and from a cached copy. The server
  serves `/_site/index.html` for `/` (§7).
- **Light by test:** `landing-view`'s tests fail if a page references
  `/assets/`, `/wasm/` or `/config.json` (the app's files), loads a script
  from another origin, or if one page's HTML + CSS goes over its budget.

- **Fonts:** Archivo (variable width and weight) for display, Noto Sans (the
  apps' own body face) for text, JetBrains Mono (the apps' labels and
  numerals) for data. All SIL OFL. The comps load them from Google Fonts
  for convenience; the build **self-hosts them** (privacy, one fewer
  origin, no COEP trouble, `font-display: swap`).
- **Screenshots:** `just web-apps` + `tests/web/apps-check.mjs` already
  capture each app at 1440 and 390. The comps reuse those PNGs
  (`landing-comps/shots/`, from the apps-web run). The comps crop the "The
  made-up library" banner and the sidebar with CSS. The build should do it
  at capture time (a `--chrome=none` clip in `apps-check.mjs`, or a library
  with a config so the banner isn't there) and emit WebP/AVIF at 1200 and
  2400 wide with `width`/`height` set, `loading="lazy"` except the hero
  (preloaded). The demo library (a "Sunday Morning" set, "Steady Ground")
  is synthetic; keep the "demo library" captions.
- **Logo and favicon:** `apps/{session,ignition,signal}/bundle/ios/icon.svg`
  exist and are the real marks (amber, blue, green lamps on near-black). The
  comps use a placeholder mark for all four; FastTrackStudio has no icon
  yet (open question).
- **Performance:** target < 60 KB of HTML + CSS per page before images,
  no wasm, one deferred script, LCP is the hero image. **Accessibility:**
  landmarks, a skip link, visible focus ring in the app's colour,
  contrast ≥ 4.9:1 for every text pair in both themes (measured: body
  17:1, secondary 10:1, tertiary 6.5–7.2:1, accent text 4.9–10.7:1, text on
  an accent button 5.3–10.7:1), `prefers-reduced-motion`, one `<h1>`,
  headings in order, the strip is a nav with `aria-current`.
- **Themes:** follows the system, light and dark both designed (comps:
  switch in the COMP bar). Not a user-facing toggle at launch.

## 6. Look: one family, four accents

Taken from what the apps already are: the Console's near-black panels and
hairlines, "every number monospace, every state an LED", the section strip
(green verse, blue chorus, purple bridge) every app draws, and each icon's
lamp colour.

| app | accent (dark) | accent on light | where it comes from |
|---|---|---|---|
| FastTrackStudio | `#2DD4C4` teal | `#0B6E63` | the launcher's teal mark in the shared shell; the hub colour. **Proposal**, the app has no icon yet |
| Session | `#2E9BFF` blue | `#0A56C0` | `apps/session/bundle/ios/icon.svg` |
| Ignition | `#FF8A2B` amber | `#B24A08` | the icon and the Console (`#FF9A1F`) |
| Keyflow | `#A78BFA` light purple | `#6D28D9` | its window's deep purple `#6D28D9`, lighter where it is ink on the dark |
| Signal | `#2FD673` green | `#0E7C42` | `apps/signal/bundle/ios/icon.svg` |

The apps themselves use the same accents and hues, dark first, as
`launcher_view::theme` (docs/apps.md, "Each app its own look"): the comps'
dark neutrals are the apps' (same lightness steps, chroma per app).

Each page commits to one accent as a saturated **field** the product
overlaps (not a sprinkling), tinted neutrals toward that hue, Archivo at
wide settings for display, mono for versions, sizes and timecodes. The three
sub-pages share the apex's frame so the family reads as one thing.

## 7. Deploying beside the apps (not done; for the infra repo)

Caddy on the architect VPS, as Studio's site is today (infra
`modules/services/studio-web.nix`; `hosts/architect-vps/_data/`). One site
directory per host, composed by CI, so the landing and the app ship
together and roll back together:

```text
/srv/sites/<host>/            the app's `dx bundle` output, exactly as #1165 writes it (index.html, assets/, wasm/, config.json)
/srv/sites/<host>/_site/      the landing (index.html, site.css, site.js, fonts/, shots/, og/, icons)
/srv/sites/<host>/robots.txt, sitemap.xml   the landing's two root files
```

Sketch (illustrative, not applied; the deploy agent owns the real one):

```caddyfile
session.fasttrackstudio.app {
	encode zstd gzip
	root * /srv/sites/session

	# links saved while the app still answered at "/" (remove after a month)
	@oldquery {
		path /
		query setlist=* song=* mode=* lights=* org=* tab=* place=* share=* follow=* realtime=*
	}
	redir @oldquery /home?{query} 302

	# "/" is the landing; /_site/* is its files
	@landing path / /_site/*
	rewrite / /_site/index.html
	header @landing Cache-Control "public, max-age=300, stale-while-revalidate=86400"
	header /_site/fonts/* Cache-Control "public, max-age=31536000, immutable"

	# everything else is the app: isolation headers and noindex only here
	@app not path / /_site/* /robots.txt /sitemap.xml
	header @app {
		Cross-Origin-Opener-Policy same-origin
		Cross-Origin-Embedder-Policy require-corp
		Cross-Origin-Resource-Policy same-origin
		X-Robots-Tag noindex
	}

	handle /studio/api/* { reverse_proxy <drive-node> }   # as #1165 wires it

	# SPA fallback for every non-file path that isn't the landing
	# Ignition only: path /stage/* falls back to /stage/index.html first
	@appmiss {
		not path / /_site/* /robots.txt /sitemap.xml
		not file
	}
	rewrite @appmiss /index.html
	file_server { precompressed br gzip }
}
```

Two things to keep true: `rewrite / /_site/index.html` must win over
`file_server`'s own `index.html` for `/` (it does, directive order), and a
request for `/index.html` is the app, not the landing. A request for
`/_site/index.html` serves the landing too; its `<link rel="canonical">`
says `/`.

Caching: the landing's HTML `public, max-age=300, stale-while-revalidate=86400`;
hashed assets and fonts `immutable`; the app's own headers as today. CI: a
`landing` job builds `apps/landing` and composes `site-<host>.tar` (the app
bundle from #1165's `just web-apps`, plus `_site/` and the two root files),
triggered by a push that touches `apps/landing`, `features/places/landing` or
the apps, and by `release: published` so the links rebuild. Per host the
infra repo adds nothing new beyond the matchers above.

## 8. SEO and sharing

| per page | value |
|---|---|
| `<title>` | `FastTrackStudio: plan the set, prep the gig, send the mix` · `Session: full multitracks, mixer, editor, chart and lyrics` · `Ignition: a lighting console that knows the song` · `Signal: your rig, patched to the song` |
| description | one sentence, ≤ 160 chars, in the comps' `<meta>` |
| canonical | `https://<host>/` |
| Open Graph / Twitter | `og:title`, `og:description`, `og:url`, `og:site_name`, `og:image` (1200×630 per app: the app's colour field, its name, one real screenshot; built by `just landing-og` from an `/og/<app>` template page), `og:image:alt`, `twitter:card=summary_large_image` |
| structured data | `SoftwareApplication` (name, category, OS list, url, description, publisher). **No** price, rating or review fields: none exist |
| crawling | `robots.txt` allows everything (a crawler must be able to read the `noindex` header, so the app's paths are **not** disallowed); every non-landing response sends `X-Robots-Tag: noindex`; a one-URL `sitemap.xml` per host lists `/` only |
| icons | each app's `icon.svg` as favicon and apple-touch-icon |
| themed browser chrome | `theme-color` for light and dark |

## 9. Claims to confirm before anything ships

Copy in the comps that goes beyond what is built today (the product docs
mark these as designed, not shipped). Each is either confirmed by the owner,
softened, or removed before launch:

| claim (page) | status in the repo |
|---|---|
| Clients "comment at the exact moment and approve a version" (FastTrackStudio) | `docs/apps.md` lists mix reviews as FastTrackStudio's job ("listen, comment, approve"); the listen/render path exists, the review screens are not built. The preview is labelled |
| Reference audio "in sync with the chart and the lyrics" with notes (FastTrackStudio) | decided (owner, 2026-12-11); `apps/fasttrackstudio` does not exist yet |
| Signal "follows Session": progress bar and chart on screen, patch changes fired at the section or bar (Signal, Session) | owner decision 2026-12-11 (`docs/apps.md`, 5562979dd); designed, not built: the Signal web app has no progress bar or chart yet, so the preview is labelled; `signal_live.rs` runs the rig on a track today |
| "Session mixes and routes; processing is Signal's job" | owner decision 2026-12-10; the extraction is step 5 of the order, not done |
| Ignition "follows Session's clock, Ableton's, or its own" | built: `--follow-session`, Ableton follow, `--own-clock` (`docs/apps.md`) |
| "a seek shows the show's state, not every hit replayed" | built, tested (`apps/ignition/tests/integration/seek.rs`) |
| Ignition MCP, `claude mcp add ignition -- ignition mcp`, tools `actions`/`describe`/`script`/`studio.use_song`, one undo step per change | built (`docs/ignition/mcp.md`, `docs/agents/lighting-live.md`) |
| iPhone/iPad "sACN" (Ignition) and browser "drives a lights machine over the lights link" | `docs/apps.md` platform table |
| TestFlight for each app | `docs/apps.md` order: Ignition iOS first, then Session, then Signal; internal groups only |
| Modes Control · Synced · Follow · Full, one line each | `docs/devices-and-modes.md` (Control and Synced "running"; Follow = Ableton) |

## 10. Open questions for the owner

1. **FastTrackStudio's colour and mark.** Teal is a proposal taken from the
   shared launcher shell; the app has no icon. Keep teal? Is there a mark?
2. **The apex's primary download today.** Until FastTrackStudio ships its
   own installer, its button is the **Studio** build (which contains the
   planning features, and all four apps). OK to say so on the page ("Studio
   build · includes all four"), or hide the desktop buttons on the apex
   until its own file exists and lead with **Open in browser**?
3. **Per-app installers and Windows.** Will releases carry
   `Session-…`, `Ignition-…`, `Signal-…`, `FastTrackStudio-…` files on the
   same tag (the matrix is built for it; `macos.sh` already can), and
   `linux.sh` an `APP=`? Is Windows or an Intel Mac planned (a column
   either way)?
4. **TestFlight link.** The pipeline uploads to internal groups only, which
   have no public link. The comps show "TestFlight · Beta · invite" with a
   placeholder anchor. Do we open an external group (public link, Beta App
   Review) or show "request access"?
5. **Sign in from the landing.** Should **Sign in** go straight to the
   issuer (needs `/home?signin=1` handled in `web-drive-access`), or land on
   `/home` where the app offers it?
6. **Verifying downloads.** Publish the minisign public key (and a "Verify"
   line on the page)? The release already has `SHA256SUMS.minisig`.
7. **The home route's name.** The plan says `/home` (the app's `Place::Home`);
   you wrote `/overview` as an example. Which? (One constant: the landing's
   "Open app", the Caddy shim, `apps-check`.)
8. **The app's side of the rule.** `studio-web` has no path router today
   (query words and `/s/<org>/<token>`); it needs to treat `/home` (and
   later `/home/<place>`, deep links such as `/setlists/<id>`) as the same
   page, and to use full navigations back to `/`. Is that for the integrator
   or a task of its own?
9. **Copy:** the claims in §9, and the headline for each page. The comps
   carry one proposal each.

## 11. Order of work after approval

1. Integrator: the apps answer at `/home` (the home route, §2); deploy
   agent's Caddy (`/` → landing, SPA fallback elsewhere, COEP off for the
   landing) and `apps-check` updates. No base path, callback or issuer
   change.
2. `landing-release` with the fixture tests; the JS twin and its parity test.
3. `landing-view`: frame, strip, download matrix; the four pages from the
   comps' copy; ssr tests.
4. `apps/landing`, fonts, screenshots at capture time, OG images, icons.
5. CI job and the `release: published` trigger; infra change; `APPS_LIVE`
   checks of `/` and `/home` on all four hosts.
6. Replace each labelled design preview with a real capture as the screen
   ships.

## The comps

| file | page |
|---|---|
| `landing-comps/fasttrackstudio.html` | apex |
| `landing-comps/session.html` | Session |
| `landing-comps/ignition.html` | Ignition |
| `landing-comps/signal.html` | Signal |
| `landing-comps/shots/` | real screenshots of the web apps (demo library) the comps crop |
| `landing-comps/src/` | the generator (`node src/gen.mjs .` from `landing-comps/` rewrites the four files) |

Real vs placeholder: product screens are **real captures** of the web apps
(demo library, banner and sidebar cropped away). Anything labelled "Design
preview" or "Illustrative" is coded and stands in for a screen that does not
exist yet. The release logic in the comps is real (it calls GitHub, picks
assets with the rule in §4, and shows the fallback). The COMP bar is not part
of the page.

The comps open from disk, so their screenshots are relative (`shots/…`) and
their app links (`/home`) don't resolve; in the build every landing file is
`/_site/…` (§5).
