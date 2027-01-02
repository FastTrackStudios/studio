# Four apps: FastTrackStudio, Session, Ignition, Signal

Owner, 2026-12-10: Session, Signal and Ignition become separate apps again,
in this repo, built independently: "instead of needing a single super app,
we will have coordinated applications in different domains that work
together". Each ships on desktop, the web and mobile (iOS; Android later).
This replaces the one-app target of `docs/one-app.md`; the crate work done
for it (feature crates, platform implementations, assemblies, thin
binaries) is the foundation, only the app boundaries change.

## The family

The [shared design reference](../taste/fasttrackstudio/README.md) covers product marks, colors, typography and controls for studio and live use.

| app | its domain | holds |
|---|---|---|
| **FastTrackStudio** | the organization; the hub | setlists and their planning, teams, shares, client reviews; opens the other three when they're needed (below) |
| **Session** | the main DAW: the song, its timeline and sync; the coordinator the others open and sync with | songs and sessions (tracks, timeline, structure), recording, transport, sync across devices, the device map; makes the charts automatically |
| **Ignition** | lights and the visualizer, synced with Session | each song's light shows (`<song>/Ignition/<show>.ignition`, the sidecar its session names with `light-show "…"`), the desk, the busk, DMX out, the 3D stage |
| **Signal** | the rig, and all of the family's DSP | profiles, patches, the live rig, live patch changes synced to Session with the song's progress bar and chart; every effect and instrument (the sampler too), offline analysis; inside Session it loads like a plugin, and it ships as a plugin for any DAW |

## No launchers; FastTrackStudio is the hub (owner, 2026-12-15)

"It should just be a lighting application", and the same for Session and
Signal, their apps and their web demos: **no app has a launcher, a Home or
a set Overview in front of it.** Each opens straight into its main UI:

- **Ignition:** the stage visualizer, the Console/busk, the transport and
  the arrangement.
- **Signal:** the rig screen (Perform) with the rigs last open loaded, each in
  its tab. Home, the first tab, is where another is opened, made, copied,
  renamed or deleted (owner, 2026-12-24: tabs, as Session and Keyflow have
  them); the window opens on it only when every rig was closed.
- **Session:** the DAW (arrangement, tracks, transport). With nothing to
  open, it starts a new session.

Each app remembers what it last had open (a setlist, a profile, a session)
and opens straight into that. What it opens is chosen **inside** the main
UI: a sidebar, a song list, an Open menu or command. A web demo opens the
main UI with its demo content already loaded.

"The full setlist integration part is going to be up to the main
FastTrackStudio app and website. It opens everything else when needed, and
is the central platform to manage all of these things."

**One library, the same screens in every app (owner, 2026-12-24).** "We want
to organize songs and setlists and open that same data in any of our apps …
so that UI can be the setlist management for all of them", and those screens
are Studio's own ("make sure we use that instead of making a whole new one"):
`features/places/launcher/launcher-view`. They show every set and song, make,
rename, copy and reorder a set, and open a song from it; each app shows its
own part of the song. An entry is a Session project (owner, 2026-12-24:
"keyflow ignition and signal just should be open session projects and playing
them back"): opening it opens that same `.session` in any app, Keyflow on its
chart, Signal on its rig, Ignition on its lights. The screens are reached from an app's main UI, never a page in
front of it. Lineups, people and sending a set to the band stay
FastTrackStudio's. (This replaces "Setlist planning and management live only
in FastTrackStudio".)

This supersedes the Overview landing described below (FastTrackStudio's
section, the phone navigation, the web builds); the tab sets of each app's
view still hold.

**Every app plays the whole timeline.** All three read a song's session for
its structure (sections, bars and beats, the tempo map, markers) and run
their own timeline playback, locked to the coordinator's position. Ignition
plays its show against that timeline, Signal its patch changes; neither is a
thin receiver of cues. Only Session plays the tracks. Ignition on its own
clock plays each song's reference, nothing else, on a computer and in a
browser (see Ignition's playback); joined to another device it leaves the
sound to it. Signal, with no show to follow, plays the set's song beside the
rig from its own Play (its tracks, or its reference, as the set says), on a
computer or a phone; following one it is silent.

**Signal shows the song while it plays (owner, 2026-12-11).** Like
Ignition, Signal carries the song's progress bar (sections, bar and beat,
the playhead) and its chart, synced to Session's transport: the player
sees where they are and what comes next while Signal fires its patch
changes live at the right section or bar. The chart comes from the same
crates as Session's and FastTrackStudio's; Signal displays it, it doesn't
edit it. (Built: the patch changes, and, since 2026-12-12 (#1179), the
progress bar and the chart on the desktop's rig screen: the song strip
around Session's `progress_view::ProgressBar` and the chart pane,
`features/signal/app/signal-pages` (`song_strip.rs`, `chart_pane.rs`).)

**Signal in Session is a CLAP plug-in (owner, 2026-12-19).** Signal keeps
its own app, but Session doesn't compile it in: Session loads the Signal
CLAP (`apps/signal/clap`) on a track, as any host could. It sees its track's
timeline through `com.fasttrackstudio.timeline-notes.draft/1`, a CLAP extension
Session implements on the host side and other hosts can too
([`docs/specs/clap-timeline-notes.md`](specs/clap-timeline-notes.md)). It
plays the timeline ahead of the transport (each legato transition started
early, the note on the grid, no latency), and live input on each patch's
live version. Built: the extension, Session's host side, the CLAP with the
sampler (2026-12-19). Not yet: the rig's chain in the CLAP, its editor.

**Signal's layout is old Signal's (owner, 2026-12-11).** On an iPad, a
desktop and the web (any width past a phone's) Signal's view is the old
Studio's Signal screen, from `legacy` (`guitar-ui/src/tablet`): a **top
row** of the sidebar's toggle and tabs (Preset · Profile · Setlist), then
the audio settings (the interface and its rate, round trip and xruns, the
MIDI and Audio lights, the meters; Load rig where the old had Start
audio); a **sidebar** (the profile's stacks and patches, or the set and
the song Session plays); the macro bar, the block view and the switches in
the middle; and the **foot bar** of docks (Routing · Browser, Macros,
Switches · FX), with the way back to the Overview at its left (no Overview
since 2026-12-15: see "No launchers"). A phone
keeps the launcher's pages (Signal · Switches · Macros · Browser).
`signal-live-view`'s `SignalLive` is that screen; `signal-pages` lends it
the mode, the link, the set and the way out (`Around`). Its colours are
`signal-live-view`'s `tokens`, one file: Blitz draws no `var()` in an SVG
paint, so the tokens are values, not CSS variables.

## Session opens into the DAW (owner, 2026-12-15)

Session has no launcher or Overview page in front of it, on the desktop,
the web or a phone. It supersedes "each app lands on its Overview" below,
for Session.

- **Startup:** Session opens straight into its arrangement, tracks and
  transport.
- **Opening things** happens inside it: **New** and **Open ▾** (the
  recent sessions) in the arrangement's tool bar, Ctrl+N, or a command
  (`session do`, the MCP). There is no start page.
- **First run:** with nothing remembered it opens a new empty session
  ("Untitled", in the songs' folder), ready for **+ Track**.
- **Setlists:** planning, sharing and teams are FastTrackStudio's
  (fasttrackstudio.app), which opens the other apps when needed. Session
  opens what it's handed (a folder, `--setlist`).

Built on the desktop: handed nothing, Session opens the latest session
still on the disk, else a new one (`launch::session_to_open`); headless
(an agent's) it opens only what it's handed. Not yet: the web and phone
builds still land on Home.

## FastTrackStudio: the organizational app (owner, 2026-12-11)

FastTrackStudio is an app of its own, at **fasttrackstudio.app**: the
organizational layer that ties the other three together, and the main thing
a client sees.

| it holds | the others |
|---|---|
| teams and people, their roles and parts | read who is playing and what part |
| events, lineups and sending a set to the band | open, make and edit the same setlists and songs, on Studio's own screens (`launcher-view`, 2026-12-24) |
| shares (a setlist, a song, a part) | open what was shared |
| client work: mix reviews (listen, comment, approve) and anything else a client does | publish renders and versions for review |
| gig prep: each song's reference audio played and synced with its chart and lyrics, and notes | Session plays the full multitracks; Ignition and Signal follow |

Session, Signal and Ignition don't each carry the planning, teams and
client UI. Each opens the set and goes straight into
its own view (no Overview in front since 2026-12-15, see "No launchers") (Session · Mixer · FX · Editor,
Signal · Switches · Macros · Browser, Ignition · Busk · Show · Looks · FX · Rig). The
same sign-in (fts-auth) and storage (Drive, the VPS vault) cover all four.

Follows from this:
- Teams and lineups move out of Session (and the combined Studio) into
  FastTrackStudio. Setlist editing stays in every app (2026-12-24, above).
- FastTrackStudio is a fourth app in this repo (`apps/fasttrackstudio`),
  web first at **app.fasttrackstudio.app** (fasttrackstudio.app is its
  landing, a site apart), then desktop and iOS, built from the same
  crates (setlists, teams, people, shares, the listen/render path for
  reviews). Built (2026-12-15): studio-web's shell launched as
  `App::FastTrackStudio` with its `hub-pages` (`setlist-planner`): the
  sets coming up, a set's songs, keys, segues and notes, its lineup, the
  people, Open in Session · Signal · Ignition, and Play (a song's
  reference in Synced with the Launcher's Chart and Lyrics). The flow the
  owner set: project → setlist → send → each musician's view.
- FastTrackStudio plays: the reference audio of each song, synced with its
  chart and lyrics, plus notes: everything someone preparing for the gig
  needs (owner, 2026-12-11). Full Session is the full multitracks, mixer and
  editor. Chart and lyrics are in both Session and FastTrackStudio, from the
  same crates.

## Keyflow: the chart app (owner, 2026-12-15)

Keyflow becomes an app of its own, `apps/keyflow`, on the phone, iPad,
desktop and the web at **keyflow.fasttrackstudio.app**, and is also built
into Session the way Signal is (a module of Session, not a tab of another
app's).

- **What it does:** charts, chart setlists, transposing, parts and
  annotations, sharing a part by link, and following live playback.
- **What it doesn't:** it has no audio engine and doesn't create or run
  sessions. It edits the same song document that Session plays.
- **Who it's for:** the music director putting a rehearsal's charts
  together, and the band member who downloads it only to see the chart
  while the leader runs Session: they open Keyflow, join the running
  session in a tap or two, and the chart follows along, each person
  choosing their part and transpose.

The first-run journeys for both are `docs/onboarding/rehearsal-charts.md`
and `docs/onboarding/band-member.md`.

**Built (2026-12-18, the owner's layout):** `apps/keyflow` (`keyflow-app`,
bin `keyflow`) in the family's window, `features/ui/app-shell/app-frame`:
the same shell as Session (title strip, spaces as tabs, the transport bar),
with slots an app or a space fills from parts it registers (a toolbar row,
left and right panels, a status line), swapped, shown and hidden by one
rule. Session is one configuration (its bars, its dock in the centre),
Keyflow another (`keyflow-pages`): spaces Home and Chart; the toolbar (input
mode Text · Note · Duration, note values, dot, tie, rest, triplet,
accidentals, key and meter); the palette on the left (the chords in the
key, rhythm, structure, words, inserting at the selection); the engraved
chart (`notation_view::EngravedPage`) in the centre; Text (`.kf`, engraved
as it's typed, what doesn't read said by line) or the Inspector on the
right; the status line. Every button and key is one action list
(`keyflow_pages::actions`, `?` lists it); `keyflow do <action>` · `key` ·
`state` · `text` drive the running window over its command socket. Run it:
`keyflow <chart.kf | folder>…`, or `just keyflow-dev <folder>` hot-patched
(dx's server on :8083). Not yet: the Styx chart document and the library
shared with Session, joining a session, playback, the web build, and
Session's Chart tab as Keyflow's editor.

## One shared session (owner, 2026-12-10)

All three apps join **the same session**. One shared base serves every app,
each app adds its own layer on top, and each stays independent: it runs,
plays and edits on its own, and what changes in the shared base changes
everywhere.

**The base, shared by every app** (per song, and the setlist that orders the
songs):

- the **Reference**: the song's reference audio (which file, its hash, where
  a device gets it);
- **sections and song structure**: the regions and their names;
- the **tempo map** (bars and beats follow from it) and the **markers**.

**Layers on top of the base**, each a document of its own in the same
session:

| layer | written by | holds |
|---|---|---|
| Session | Session | audio and MIDI items, tracks, buses, sends, routing: everything else a track has; the guide's tracks |
| Ignition | Ignition (shown in Session) | the song's lighting: its show, today `<song>/Ignition/<show>.ignition` or embedded in the session |
| Signal | Session drives it, Signal plays it | patch changes and automation of Signal's parameters, and the chains' state (see Signal and DSP below) |
| Keyflow | Keyflow and Session, both editing it | the song's chart: a Styx document with typed fields (a chord's push its own field, so two people editing one chord merge field by field), often embedded in the session; its sections are the base's regions, never a copy, and its bars follow the base's tempo map and meters. `.kf` text is only the Text entry method |

An app holds the base and the layers it uses: Session holds all of them,
since it is where a song is put together; Ignition holds the base and the
lighting layer; Signal holds the base and the Signal layer. **Ignition holds
only its lighting layer**: everything else it shows (the tempo map, the
sections, the markers, the reference) comes from the shared base.

**The guide is Session's.** The click, the count-ins and the spoken section
cues (the existing guide feature: `guide` generates them as MIDI items from
a song's sections and tempo map, `guide-instrument` and `click-instrument`
sound them, `metronome` clicks the tempo map) are generated from the shared
base and played by Session only. When the structure or tempo map changes,
Session generates the guide again. Signal and Ignition don't play it, and
their apps don't depend on the guide crates.

**Live structure sync.** A section moved or a tempo point changed in one app
is one change to the base. It reaches every app and device in the session,
and each app's own engine and pages follow it. Edits are local first: an app
with no one else around (or offline) edits its own copy, and copies merge
when they meet again. An app opened alone is a session of one.

**Built from what exists, no new protocol** (the style guide's
*collaboration/one-session-every-device* and *local-first documents*):

| piece | crate | its job here |
|---|---|---|
| the documents | Loro, as `project-document` / `loro-project` do | the base and each layer, each its own document; every edit an action, stored by diffing |
| the base's values and actions | `tempo-map`, `marker` (contracts that exist), and a new `song-base` contract for the reference and the base as a whole | the base's rules |
| keeping copies identical | `sync` (+ `sync-conformance`) | updates out and in as bytes; a late joiner and a lost update are one case |
| frames on a carrier | `session-link` (frames already tag the document they're of) | the base and each layer travel on one link |
| who is here | `session` (people, devices, presence, roles), `session-host` | each app is a participant; devices and their show roles (`docs/devices-and-modes.md`) |
| the carriers | `lan-carrier`, `socket-carrier`, `loopback-carrier`, `carrier-fake` | between machines, between processes, in tests |
| the transport | `transport` (presence-like state, never saved), `transport-sync` (clock estimate, drift) | where the show is playing, each app's engine locked to it |

**The transport is shared state of the session, not a feed.** Where the show
plays (song, seconds, playing, rate, stamped in the sender's clock) is
session state like presence: not saved, sent when it changes and on a
heartbeat. Any participant may move it if its role allows (Control, the
Tracks holder); every app's own engine follows it. Today's `show-link`
(`ShowHost`/`ShowLink`, Session → Ignition, one way) is the first cut: its
clock offset from pings goes to `transport-sync`, its `steer` rule stays a
pure function, and its messages become `session-link` frames, so joining the
session is all an app does to follow it. Following Ableton (`--follow-ableton`)
becomes a source of the same state: the participant that hears Live moves
the session's transport.

**On disk** nothing changes yet: a song's `.session` holds the base and
Session's layer, its lighting is in its sidecar or embedded, as today. On
open, the file is read into the base and the layers; each app saves only
what it holds.

**Crates that follow from this.** The core every app depends on: the base
(`song-base`, `tempo-map`, `marker`, their document), `sync`,
`session-link`, `session`, `transport`, `transport-sync`, the carriers. Each
app's domain is its own feature crates on top: Session's tracks, items,
mixer and routing; Ignition's lighting; Signal's chains. No app depends on
another app's domain crates, and none on an app crate.

## Signal and DSP (owner, 2026-12-10)

**Session has no DSP of its own** beyond summing and routing: tracks, buses,
sends, the mix graph. **Everything that processes sound is Signal.**

**Signal embeds in a Session track like an effect plugin**, CLAP-style: an
insert on a track that Session hosts in process, its state saved in the
session. **Signal can also be a device of its own** (another machine, or
the Signal app on its own) that Session controls and syncs through the
shared session, as Ignition joins it.

So Signal is **one processing core behind a contract, with two hostings**.
What exists already, and where each piece goes:

| piece | exists today | in this design |
|---|---|---|
| the chain's values and actions | `signal` (contract: blocks, modules, layers, presets, macros, what an instance saves) | the contract both hostings serve |
| the processing core | `signal-dsp` (library: lanes of blocks split sample-accurately, the lock-free graph swap, macros), `signal-engine` (one processor owning a chain) | **the** core: the same processor in a track insert and on a Signal device |
| a track's inserts | `effect-chains` (contract: "the project's effects as signal chains, one per owner"); the engine's effect nodes (`studio-engine` `mix.effects`) | a track's insert *is* a Signal chain: Session's mixer calls the Signal processor, and owns no DSP |
| plug-ins | `clap_host` + `plugin_instance` (`Engine::host_plugins(folders)`; CLAP plug-ins as blocks, `BlockKind`) | a hosted plug-in is a block in a Signal chain, hosted by Signal's core |
| the live rig | `signal-performance` (contract: profiles, patches, footswitches), `signal-performance-store`, `signal-live-view` | Signal the app: the rig as a performer plays it |
| a rig reached by messages | `signal-rig-link` (Signal's screen controlling a rig in an AudioWorklet or on another machine) | the remote hosting's control path, under the shared session |
| show roles | `docs/devices-and-modes.md`: Tracks · Signal · Lights · Control, one holder each | the Signal device is the Signal role's holder |

**Hosting 1, in process (a track insert).** Session's engine runs the Signal
processor on the track's audio thread, as a plug-in host would. Its state
(the chain, its presets and macros) is in the Signal layer of the session,
keyed by the track and insert. Its parameters and automation are Session's
lanes on that track. This is how `signal_live.rs` already runs the rig on a
track; that becomes the general case for every insert.

**Hosting 2, remote (a device in the shared session).** The Signal device
joins the session, holds the base and the Signal layer, and runs the same
processor on its own audio interface. The track in Session that hosts it
holds an insert that names the remote device instead of processing: Session
sends no audio to it; the device hears its own instrument. Parameters,
patch changes and automation are written in the Signal layer (from Session
or from the device) and the device's engine plays them against the shared
transport, as Ignition plays its lighting. `signal-rig-link` carries what
isn't document state (the tuner, meters, a footswitch press).

**What the crate extraction does with this.** Session's mixer keeps gain,
pan, sum, sends and routing; every effect node moves behind the Signal
contract (in-process hosting). Plug-in hosting (`clap_host`,
`plugin_instance`) belongs to Signal's core. The Signal app is the core, its
rig and its pages, with an assembly per platform; Session depends on the
Signal *contract* and the in-process hosting's assembly feature, never on
the Signal app.

**Signal is also a plugin for any DAW, and owns all DSP (owner,
2026-12-15).**

- **As a plugin:** Signal ships as an app and as a plugin (CLAP, VST3, AU)
  that loads in any DAW, not only Session.
- **All DSP:** it supplies all of Session's DSP, including **offline
  analysis**: leveling, pitch analysis and rhythm-hit analysis.
- **The sampler:** it includes the time-travelling sampler, where an
  orchestral library starts mid-legato from what is already playing. It plays
  our libraries through the signalpack format.

In Session, the sampler gets the whole MIDI timeline and tempo map through
the FTS `host-timeline/1` CLAP extension. In another DAW it falls back to a
MIDI file loaded in Signal, or to reported latency. The standalone effect
plugins (a Reverb plugin, for example) wear the same frame faces as Signal's
blocks, one per algorithm (`docs/signal/blocks.md`, `docs/signal/faces/`).

**Signal inside Session** is a compiled-in module, not dynamic loading: its
UI crates (`signal-view`, `signal-live-view`) mount as a page of Session,
its engine (`signal-engine`) runs as a processor on Session's audio graph
(as `signal_live.rs` does today). Built alone, the same crates are the
Signal app; on another machine, Session reaches it over `signal-rig-link`.
Dynamic loading would buy nothing iOS and the web could use.

## Each app its own look (owner, 2026-12-11)

Session, Signal and Ignition looked the same; each now has its own theme,
dark first (performance screens), set **once, by the app the page is**:
`launcher_view::theme` holds one `Palette` per app and `theme::css(App)`
turns it into the tokens `style.css`'s `:root` already draws from. Web
(`Product::theme_css`, under every screen of the page, the opening and
sign-in too), desktop and iOS all mount `LauncherPage`, which injects the
same sheet from `Where.app`, so there is one copy. Studio, the combined
app, has no palette and keeps the shell as it was.

| app | accent | hover · pressed | ground (desk · surface · rule) | success · warning · error |
|---|---|---|---|---|
| Session, modern blues | `#2E9BFF` | `#55B2FF` · `#0385E7` | `#05080F` · `#0E141D` · `#272E38` | `#4AD496` · `#F4C352` · `#FD7273` |
| Ignition, warm amber | `#FF8A2B` | `#FFA456` · `#E67400` | `#0A0807` · `#161311` · `#302D2B` | `#5FD37F` · `#EFD956` · `#FE626C` |
| Signal, modern greens | `#2FD673` | `#61EB8F` · `#00BF5D` | `#050A06` · `#0E1610` · `#283029` | `#43D5DC` · `#FAC053` · `#FD7273` |

- Surfaces are tinted toward the app's hue (Ignition's barely); text is
  tinted the same way. The accents
  are the landing pages' (`docs/web/landing.md`, "Look"); the comps use the
  same hues and numbers.
- Roles: the accent is links, the current tab (accent over a soft accent
  fill), the primary button and the transport's play; its hover, pressed
  and the focus ring (the hover colour) come with it; `accent_ink` is the
  text on an accent fill. A status is never the accent: Signal's success is
  cyan-green.
- Held by tests (`theme.rs`): every text colour ≥ 4.5:1 on every surface,
  the ink on an accent fill ≥ 4.5:1 at rest, hover and pressed, the focus
  ring ≥ 3:1, every token a theme sets exists in `style.css`, the accents
  are the ones written in `landing.md`.
- The rig's whole screen (`signal-live-view`, past a phone's width on the
  desktop and iPad) draws with inline styles, and Blitz drops an SVG paint
  that uses `var()`, so its colours (`tablet/tokens.rs`) are values: Signal's
  palette written out, each token named for its role (desk, sheet, rule,
  ink, accent as `LIVE`, hover as the focus ring, warn, err). The crate
  cannot depend on `launcher-view` (the layout gate: every crate under it
  would recompile this one), so `signal-pages/tests/theme.rs` holds each token
  to `theme::SIGNAL`. Change a Signal colour in both places and that test
  says if one was missed. The web build draws the launcher's pages, not this
  screen.
- Not themed, on purpose: meters, track and key colours, the lighting
  colours, the Console, the stage feed, the arrangement and mixer (theme
  packs), the rig's routing-canvas block faces, the tuner, and the Signal
  page's own panels (`signal-widgets`).
- To change one: edit its `Palette` in `theme.rs`, then the same numbers in
  `docs/web/landing-comps/src/gen.mjs` (`APPS`) and the table above (and,
  for Signal, `tokens.rs`).

## Keyflow: the charts, an app of its own (owner, 2026-12-15)

Keyflow, the charting tool, is an app of its own, `apps/keyflow` beside
Session, Signal and Ignition, built independently from shared crates, and
it loads inside Session as Signal does. It is also what a band member
downloads when all they want is the chart: they open it, join the Session
that is playing, and read along.

- **Does:** reads and writes charts (Keyflow `.kf`), brings in ChordPro and
  MusicXML, saves MusicXML and MIDI files, steps through a chart
  setlist, transposes, picks an instrument part, annotates, shares a part
  by link, and **follows live playback**: the chart scrolls and lights the
  section and bar while Session or Ignition plays elsewhere.
- **Joining a playing Session is a first-class path**, on Home: one or two
  taps (a code or link from Session, the last one joined remembered, nearby
  sessions once the LAN beacon exists). The chart follows Session's song
  changes and its transport; each person's part and transpose are their
  own, never sent back.
- **Doesn't:** no audio engine, never creates or runs a Session. At most
  it plays the song's reference and a click. It edits the same song
  document Session plays (one song document).
- **Where:** phone, iPad, desktop, and the web at
  `keyflow.fasttrackstudio.app/editor` (`/` is its landing page, `web/site`;
  `docs/web/landing.md`). Sign-in is fts-auth; setlists and songs
  come from the account (the VPS vault).
- **Opens into:** Home (editing together, then the library and its
  snippets, New chart) and Charts; no
  launcher. Its own look from one set of product tokens: **deep
  purple** `#6D28D9` (white on it; `#A78BFA` where it is text) on the
  family's neutral greys, untinted (desk `#0D0E10`, surface `#1D1E22`,
  rule `#2A2C31`).
- **Rehearsal charts** (`docs/onboarding/rehearsal-charts.md`) start
  here: a musician's part link opens their part in Keyflow.

### The chart, its text and the song's structure (owner, 2026-12-18)

**The chart and Session never drift.** A section *is* a region of the song
(a `marker::Region`, its id stable); the chart's sections and bars are
those regions on the song's tempo map and nothing else. The typed chart
(`chart-document`, in the `.session` as `chart-header` and
`chart-sections`, in the shared document a record a section, bar and
chord) names each section's region by id and never copies its name or
span. Any change to the structure, in Keyflow or in Session, is one edit
to the shared document that both apply.

**Structure changes move the song, never splice it** (`song-structure`):
inserting, removing, growing, shrinking or moving a section is planned as
one batch of the song's own actions, one undo step:

- items move whole, never cut: an item belongs to the region it starts in;
  when a section grows or one is inserted, everything starting at or after
  that point shifts by the length inserted (and back when one shrinks or
  goes);
- automation points, the tempo map's segments and the markers move the
  same way;
- an item that crosses the changed boundary isn't cut and doesn't move: it
  is listed in the edit's **needs a look** note, for the owner to act on;
- moving a section (the Chorus dragged before the Verse) reorders the
  regions, each taking its items, automation, markers and tempo segment.

**The text is an input method over the typed chart.** The typed chart is
the truth: every section, bar, chord, push, hit and melody note has a
stable id and its own fields. The text is generated from it; an edit on
the chart rewrites only the lines it touches. Typed text is read back by
re-reading only what changed, matched to what was there by id and span,
and applied as edits to those elements, so an element keeps what the text
can't say while its text is still there. What has no text form is shown
as one atomic token (`⟨melody: Lead, 4 bars⟩`): moved or deleted whole,
never damaged by typing around it; deleting it deletes the element
(undoable).

**Linked sections, like pooled items.** A section's bars are a *content*
of the chart; a new chorus is linked to the existing one by default (both
sections name the same content), and editing either edits both. Each
linked section may override parts of it: a bar of its own, an extra hit,
a push only this time, its own lyrics. **Unlink** makes it a copy of its
own. In Session, duplicating a region makes a linked section; deleting a
region removes that occurrence and keeps the content (undoable). In the
text a linked section is its header, one line naming what it is
(`CH 2 = CH 1`) and its overrides.

Built so far: sections bound to regions by id (`session-chart`), regions
kept in place when a chart is laid again (`chart-apply`), the typed chart
in the `.session` and the shared document (two people's edits to one chord
both land), the Text panel and the chart selecting each other. On
`keyflow/chart-document`: `song-structure` (insert, remove, resize and move
a section, the audio moved whole, what crosses a boundary listed and
counted), linked sections (Again links; a chord written in a linked
section is its override, `bar N:` in the text, and keeps to its bar when
the content gains or loses one; Unlink copies), only the touched lines
rewritten. Also on the branch: the palette's bar marks (dynamics, repeats
and endings, road signs, tempo and meter changes: `chart::BarMark`,
written as Keyflow writes them); the Text panel coloured mark by mark;
snippets (`<name>.snippet.kf` in the library, engraved their own size,
kept from selected bars and dropped in from the palette: `chart::WriteBars`);
the chart heard (Session's engine, handed the song as a value; the chart's
MIDI voiced by `chart_midi::piano` on a piano track of its own,
`chart-playback`, with the Salamander Grand pack); rhythm input that writes a bar back
as it was written (1523 of the owner's 1608 bars, `features/music/INPUT.md`).
Every chart open in Keyflow is a copy of a Loro document
(`keyflow-desktop-assembly::live`: `project-document`, `session-host` on
`socket-carrier`, the folder's lock saying who hosts it): a song's is its
song's, joined when Session or another Keyflow has the folder open; a
chart alone has one of its own (its text a Loro text, `chart-text`, so two
people typing merge character by character). Every edit is the
document's action, so Ctrl+Z is the document's undo, each person's own;
who else is on the chart (`session::Presence::chart`) is drawn in their
colour on the page and in the text, with a row of who's here.
A chart is built without its text: sections added by kind with their
bar count and named with a note (`Chorus (down)`), the header (title,
credit, count-in) in the Inspector, cues (Ctrl+E) and words with their
place (`:2.5 …`, Ctrl+L) typed on the page, chords typed beat by beat
(Space, Tab), copied and pasted bars, and hits in note input: ties,
accents and staccatos, triplets, a chord retyped (C → C/D) and `/` for a
chord's note value. JT's Recital's Drive To LA was built both ways (typed,
and with the palette and the cursor) and engraves as its original does,
element for element (`notation-view`'s `two_charts_engrave_the_same`).
Not yet: atomic tokens (no element without a text form exists yet),
Session's own duplicate and delete gestures (`session_chart::structure::edit`
is the API), playback on the web, tuplets in note input.

**Crates** (the style guide's crate layout; nothing in Signal or Ignition
changes):

| crate | kind | holds |
|---|---|---|
| `features/music/chord-charts/keyflow-pages` | ui | the screens: Home (join, setlists), a set's songs, the chart (`notation_view::EngravedPage` on the transposed text) with its part and transpose bar; the pure model under them (the library as values, what is open, a person's view, a join code, which song and place a followed show means) |
| `apps/keyflow/desktop-assembly` (`keyflow-assembly`) | assembly | the library from its folders (`setlist-files`, `studio-config`), joining a Session (`lan-carrier` + `follower` on the show link) |
| `apps/keyflow/web-assembly` (`keyflow-web-assembly`) | assembly | the browser's library: the account's songs on Drive (listed, read when opened, made, saved; `keyflow-drive`'s rules), or the made-up charts as examples when nobody is signed in |
| `apps/keyflow` (`keyflow-app`) | app | `keyflow` (desktop) and `keyflow-ios` (phone and iPad, feature `phone`), thin; its `Dioxus.toml` for `dx bundle` |

Session's chart pane draws `keyflow_pages::ChartSheet`, so there is one
chart UI; the chart crates (`chart`, `chart-editing`, `chord-chart`,
`notation-view`, `part-charts`) are used as they are.

**Installed** (2026-12-24): `just install-keyflow` (`scripts/desktop/install-app.sh`, shared with
`just install-session`): on a Mac the signed `Keyflow.app` (`APP=keyflow scripts/bundle/macos.sh`)
into `/Applications`, on Linux the release build under `~/.local`, with a launcher entry. Opened from
its icon it keeps charts in `Keyflow` in the Documents folder (`apps/keyflow/README.md`).

## The layout: 3 apps × 3 platforms

Nothing is desktop-only by structure: every app is a ui crate (its pages and
routing) over contracts, an assembly with a feature per platform naming the
implementations, and one thin binary package whose platform is a feature.

```
features/<area>/…                         shared feature crates (contracts, libraries, ui, impls)
features/session/song-base/…              the shared base: song-base (contract), its document, on tempo-map and marker
features/places/session-app               ui: Session's pages and routing (from apps/studio's launcher, screen)
features/lighting/ignition/ignition-app   ui: Ignition's pages and routing (Console, Looks, FX, Rig, stage feed slot)
features/signal/signal-app                ui: Signal's pages (profiles, rig, switches, tuner)

apps/session-assembly   features desktop | mobile | web: the engine, storage, stage feed, audio session, joining the shared session
apps/ignition-assembly  features desktop | mobile | web
apps/signal/desktop-assembly    features desktop | mobile | web
apps/session            thin binary: `main` per platform (cfg), Dioxus.toml (bundle ids, macOS/iOS/web sections)
apps/ignition           thin binary
apps/signal             thin binary
```

Per platform, what each assembly names:

| contract | desktop | mobile (iOS; Android later) | web |
|---|---|---|---|
| window shell | `app-shell-native` (Blitz) | `app-shell-native` + `window-scene-ios` | the DOM (`dioxus/web`), wasm-split |
| timeline playback + lighting engine | `studio-engine` (native, real time; `Output::Null` for Ignition and Signal) | the same, in process | `studio-web-engine` (AudioWorklet clock) |
| storage (`setlist::SetlistStore`, a song's files) | `setlist-files` | `setlist-files` over Documents + `library-bundle` | Drive over HTTP |
| DMX out (Ignition) | `dmx-artnet` (sACN, Art-Net, USB) | `dmx-artnet` (sACN), a backup holder | none: drives a lights machine over `ignition-link` |
| 3D stage feed (Ignition) | `stage-feed-viewer` (visualizer-3d process) | `stage-feed-inprocess` (Metal textures) | `stage-feed-inprocess` (WebGPU), later |
| joining the session (carrier) | `lan-carrier`, `socket-carrier` | `lan-carrier` | a WebSocket carrier |
| Signal hosting | in process (track insert) or remote | in process or remote | remote, or in process in the AudioWorklet |
| audio session | `audio-session-none` | `audio-session-ios` | `audio-session-none` |
| crash reports | `crash-report` | `crash-report` | the console |

Builds: `dx bundle` from each binary's folder with `--features desktop |
mobile | web` (`scripts/bundle/<app>-<platform>.sh` add what dx doesn't:
signing, notarizing, resources iOS can't take). Bundle ids:
`app.fasttrackstudio.{session,ignition,signal}` (+ `.mac` on macOS, as
Studio's). `cargo xtask layout` checks each crate's kind; an app depends on
assemblies, ui, libraries and contracts, never on another app.

**Versions (owner, 2026-12-10).** Every app of the family shows one
CalVer version, `YY.M.MICRO` like Studio's (this month `26.12.N`), on iOS,
Mac, Linux and web. It comes from the repo's one source,
`[workspace.package] version` in `Cargo.toml`: what `release.sh stamp`
writes from the tag (into `.release-version` and the manifest), what dx
writes into each bundle and `CARGO_PKG_VERSION` shows in the app. No app
or Dioxus.toml carries its own. `scripts/bundle/lib.sh`'s `app_version`
reads it (`VERSION`, else `.release-version`, else the manifest);
`ios.sh` and `testflight.sh` set `CFBundleShortVersionString` from it,
`macos.sh` and `linux.sh` name their files with it, and a web build takes
the crate version dx reads. The build number stays the upload's unix time
(`BUILD_NO`). `26.12.x` sorts above the first Ignition upload's `0.2.0` in
App Store Connect.

**Before a release's tag:** `just check-ios` on a Mac with Xcode (airlock)
compiles every iPhone app for iOS and bundles nothing. A pull request's
checks never build for iOS, so it's the first to see a crate that can't be.

**Ignition's playback (owner, 2026-12-10).** Inside an opened show, on
every Ignition tab (not Realtime's busk), Studio's transport (play/pause,
the song and section before and after) sits under the song's progress
bar, the shared one Chart uses (`progress_view::ProgressBar` through
`SongProgress`): a tap on a section jumps to it, a drag seeks where it's
let go. The bar always shows the playhead Ignition follows; who the
presses drive is the clock's:

| Clock | The presses and seeks go to | Ignition hears |
|---|---|---|
| Own (the default: desktop and phone) | Ignition's own engine | each song's reference, on this device |
| Follow Ableton (`--follow-ableton <host>`, or the link menu) | Ableton, through Studio Link (Ignition is Live's remote: `route`, `remote_perform`) | each song's reference, locked to Live (the reference monitor: `audio_output.set_reference_monitor {on, outputs}`; `--null` for none) |
| Follow Session (`--follow-session`) | Session, over the show link (`show_link::Ask`; the engine's `Leader`) | each song's reference, chasing Session (`follower::Chaser`, `ChaseRules::AUDIO`: bent up to 1 % kept from pitch, a jump past 150 ms) |

The reference monitor is this device's setting (kept with the output
choice, never in a song): on unless turned off, on the master's outputs
unless a pair is named (`outputs: 3` is outputs 3-4; `master: true` puts it
back). It only acts in reference mode, so a follower hears whether it's in
time. Every follower's following is the `follower` crate's
(`features/session/transport-link/follower`): the source, how the link
stands, where the show is and its section, and the chase.

On a seek the lights are the show's state at that point, not its hits
replayed (`apps/ignition/tests/integration/seek.rs`, on the recital). The phone build
ships the references encoded as Studio's does (`ios.sh` `PROXIES=1`, the
default for Ignition too). The Home screen's clock choice comes with its
design.

**Top-level navigation is the app's (owner, 2026-12-11).** Every app shows its
own places and no other's, on the desktop's sidebar, the phone's pill and the
web alike, chosen in one place, `App::places` (`launcher_model::navigation`):

| app | places | its view's tabs |
|---|---|---|
| Session | Home · Setlists · **Sessions** | Session · Mixer · FX · Editor |
| Ignition | Home · Setlists · **Shows** | Ignition · Looks · FX · Rig (+ More) |
| Signal | Home · Setlists · **Rig** | Signal · Switches · Macros · Browser |
| Studio | Home · Sessions · Setlists · Shows · Rig | every set (swiped) |

Session has no Signal tab and no Ignition tabs (Signal still loads inside a
Session track like a plugin: an insert, not a tab); Realtime, the busk, is
Ignition's, so Home offers it only there. `Where::within(app)` is where every
opening (a launch argument, a link, a move) ends, so a place or tab of another
app's is Home or the set's first tab on every platform; `Where` keeps its app
across every move. `tests_apps.rs` in launcher-model checks each app's set.

**Session under a thumb (2026-12-24; one frame round every page, 2026-12-29).**
On a phone and a tablet the Session set has pages of its own, all in one frame
(`session_touch::frame`, `bars`):

- **Top row**: Back, the song (pressed: the set's songs), the mode, the
  position `26.3.89` (pressed: shows or hides the transport) and the line to
  the song's computer (pressed: what it is, and leaving it).
- **Foot**: six pages and nothing else, chosen by the mode. Mix has Play · TCP
  · Arrange · Mix · FX · Review, Record has Play · TCP · Takes · Review (where
  the host records: a browser doesn't yet), Live has Play · Songs · Chart ·
  Lyrics · Mix · FX. A page nobody fills isn't in it.
- **Between them**, over the foot: the transport, and over that the song's
  sections (a press goes to one, a finger along them to a bar). Each can be
  hidden; the frame remembers both, and the mode.
- **Under the mode**: the modes, the pages this foot hasn't, the reference or
  the tracks, Redo, the app's other pages and Settings.

A page is a slot (`session_touch::Slots`): the host gives its element, else
today's own page stands there. **Mix** uses the desktop's `MixerPanel` and
`mcp.strip`. Its bank scrolls sideways with the master fixed at the right.
Drag up or down for level or pan. Two taps reset the control. **FX** is a page with a track
(`Frame::open_fx`): reached from a track's FX button, Back goes from the effect
out to the page it was pressed on.

**Arrange** on the phone and in a narrow browser uses the desktop's
`ArrangementView` with the track panel closed. Each name floats over its
lane. Swipe right from a name or past the start of the song to pull the panel
into view. Pull further for the full panel. Swipe left on the panel to close
it. The first 16 pixels at the screen edge stay free for browser navigation.

The same component handles gestures in any window (`timeline_view_model::fingers`).

| Fingers | What they do |
|---|---|
| one, moved | the lanes scroll both ways and fly on when let go |
| two | zoom: sideways the time, up and down the tracks' height |
| a tap | the playhead, on the grid |
| two taps | the item fills the page, and back; beside items, the whole song |
| a long press | an item is selected and its menu opens; a section's or a marker's; on empty lanes, a marker there |
| one on what's selected, still for a moment, then moved | the item, its edge or its fade goes along |
| one along a track's name or its level | the level, at once or after a rest |
| a long press on a track, then up or down | the track goes along |

The view follows the playhead until a finger leaves it out of sight.
Following resumes when the playhead comes back into view.

**TCP** opens the same track panel at full width (`only_tracks`). The
current theme draws `tcp.row` at both densities. Finger controls have
44-pixel targets. Pinch vertically to change the row height. Record mode
adds an arm button. Press FX to open that track's effects.

The hosts are `apps/studio-web/src/session_touched.rs` on the web (up to 900 px
wide, or 1400 where a finger points) and `apps/studio/src/touch_session.rs` in
the phone app. The desktop's pages are as they were. On a wider page in a
browser an effect pressed in the mixer is shown at the page's right with the
same page (`session_touch::EffectWindow`), the mixer beside it.

**Phone navigation in the split apps (owner, 2026-12-10; the Overview
landing superseded 2026-12-15 by "No launchers": each app opens into its
view).** No pill
swipe and no set dots. Each app lands on the Overview (Session and the
combined Studio: Overview, Teams, Chart, Lyrics; Ignition: Overview and
More); opening a setlist or a song (the round **Open** button, or
a song) goes into that app's own view, one tab set: Ignition · Looks · FX ·
Rig (the stage feed on top), Signal · Switches · Macros · Browser, Session ·
Mixer · FX · Editor. **Back** (beside the pill, the view's pages having no
bar of their own) returns to the Overview; the set page's own Open goes
into the view too. The model is
`launcher_model::navigation` (`App::view`, `Where::open_view`,
`Round::Open`). The combined Studio keeps its swipe.

**Ignition's window, as built ("No launchers" above; this replaces the
Overview and Back above for Ignition).** On desktop, phone and web
Ignition is the family's window (`ignition_pages::shell::IgnitionFrame`
over `app-shell`, amber): tabs at the top (on the web the open set's
songs), the strip with the transport and what the rig is doing (output,
blackout, the cluster), and the pages Busk, Show, Looks (looks and
colours), FX and Rig (groups and outputs), along the foot on an upright
phone and beside the stage on wider windows.
A phone on its side has one bar, no foot and no stage, its pages in two
columns. It opens on Busk and stays on its pages: no Overview, and Back
never leaves them. The set comes from the last one, `--setlist`, a link or
the web's demo; with none, Busk is played live, and the strip's Home lists
the sets to load. Loading one stops the transport busking ran, so it waits
for Play. Sets are only loaded here, never planned (that is
FastTrackStudio's). The rule is `App::is_its_view_alone`, applied in
`Where::within`, so every opening ends on it;
`apps/ignition/tests/integration/home.rs` checks it headless. Session and Signal keep
their Overview until their own change.

**Ignition is lighting only (owner, 2026-12-10).** On every platform,
Ignition has no Chart, Lyrics, Teams or Notes, no Listen and no More
items but its lighting ones (Lighting cue list, Rig and addresses, Colour
Presets): those are Session's. Its Overview is the set's songs, each with
its lighting where Session shows the key (`SongLights`: the show it names
and whether that file is here, lighting kept in the session, or none;
`launcher_home::song_lights`, read when the set opens). Open goes to
Ignition · Looks · FX · Rig with the transport and the song's progress bar.
The model refuses the other tabs (`App::has_tab`, `App::more`);
`apps/ignition/tests/integration/home.rs` checks it headless.

Ignition still links the chart, lyrics and notation crates: it is the
`studio` crate launched as Ignition, and `chart` comes in through crates
every app shares (`actions`, `studio-engine`, `launcher-home`,
`timeline-view`, `session-people`). Dropping them is part of the crate
extraction (step 5 of the order below), not a flag on today's binary.

## Web: each app in a browser (branch apps/web, 2026-12-11)

Each app has a web build beside its desktop and phone ones. For now each
is **studio-web's shell launched as that app** (as `ignition` is the
`studio` crate launched as Ignition on the desktop): `apps/studio-web` is
a library with `launch(Product)` (`Product`: the app, its base path, its
package) and its tab sets' pages behind features; each app's web binary
is a thin `main` naming its app and the pages it has.

| app | binary | served at | pages (studio-web features) | beside the page |
|---|---|---|---|---|
| Studio | `apps/studio-web` | `/studio/` | every page (default), wasm-split | `signal/`, `engine/`, `stage/` |
| Session | `apps/session` (the same crate as the desktop) | `session.fasttrackstudio.app` | `chart-pages`, `session-pages` | `engine/` (the web audio engine: Synced · Follow · Full) |
| Ignition | `apps/ignition` itself, built for the web | `ignition.fasttrackstudio.app` | `lights-pages` | `stage/` (`apps/studio-web/stage-page`, base path `stage`) |
| Signal | `apps/signal` itself, built for the web (`signal-web` is the rig's module) | `signal.fasttrackstudio.app` | `signal-pages` | `signal/` (`apps/signal/web-assembly`'s rig) |

- (Superseded 2026-12-15, "No launchers": each opens straight into its
  main UI with the set loaded.) Each lands on a set's Overview (the `?setlist=` asked for, else the next
  one Home lists); Open goes into its view (Session · Mixer · FX · Editor,
  Ignition · Looks · FX · Rig + More, Signal · Switches · Macros ·
  Browser); Back returns. The model is launcher-model's, as on the
  desktop (`Where::app`).
- **Ignition**: each song's reference through the engine from the first
  Play, nothing else (`?mode=control`: no engine; joined to another device
  or the show link: none either). The lights go by the page's clock and the
  sound is brought to it, so they run whether or not it can sound; lights from the stage's page: the song's show, Ignition's engine
  in that page after a press, or another machine's lights over the lights
  link (`?lights=wss://…`, passed to the stage). No DMX out, as in web
  Studio. No Chart, Lyrics or Teams code in it.
- **Signal**: Control only; Load starts the rig in the page's
  AudioWorklet, as web Studio's Signal tab does.
- **Session**: Chart, Lyrics, Teams and the views; the engine on a mode
  that hears; no Ignition or Signal pages.
- The stage's page now finds its app from its own address (the path
  before `/stage/`), so one stage build serves any app's `stage/`.

**Build** (`just web-apps`, or one: `just web-app-session`,
`web-app-ignition`, `web-app-signal`): each output is
`target/dx/<package>/release/web/public`. **Check**: `just web-apps-check`
(`tests/web/apps-check.mjs`): all three served side by side, at 390 and
1440 wide, Overview → Open → each tab → Back, no console errors (the
made-up library's missing `config.json` and the venue's optional
`areas.json` are expected 404s), screenshots of each.

**With no network** each opens as it last was. Its page, wasm, engine, rig
and stage are kept by a service worker (`apps/studio-web/web/service-worker.js`,
copied beside `index.html` by the recipes; Keyflow has its own), always asked
of the network first. The signed-in account's setlists and songs are kept by
the page (`kept-drive-access`), the songs never opened here too, a few seconds
after it opens; with a connection again it reads what changed meanwhile
(`setlist_drive::catch_up`) and writes what was done here. A share link and
the demo keep nothing. Recordings aren't kept. **Check**: `just
web-offline-check`, no bundle needed.

**Sizes** (2026-12-11, `dx bundle --release`, wasm-opt `z`; brotli as dx
wrote it):

| page's wasm | raw | brotli | fetched beside it |
|---|---|---|---|
| Studio, one file (docs/web.md, 2026-12-09) | 33.5 MB | 10.2 MB | |
| Studio, split: first download | 21.2 MB | 6.03 MB | chunks on first open |
| Session | 29.3 MB | 8.50 MB | `engine/` 6.6 MB, only in a mode that hears |
| Ignition | 15.9 MB | 4.28 MB | the stage's page: 52.1 MB, 9.21 MB brotli, on opening the view |
| Signal | 15.1 MB | 4.11 MB | `signal/signal_web.wasm` 6.9 MB, on Load |

Ignition and Signal leave out the engraver (Chart), Lyrics and the
Session views; what they still carry is the Launcher, Drive's client and
Frame (vello, through crates the Launcher shares). Session isn't split
yet: its Session views as a chunk (as Studio's) would bring its first
download near Studio's split one.

**Deploying** (the owner's decisions, 2026-12-11: each app on a subdomain of
its own, `session.`, `signal.` and `ignition.fasttrackstudio.app`; 2026-12-24:
`/` is always the app's landing page, `docs/web/landing.md`, and the app is at
`/home`, Keyflow at `/editor`, and everywhere else). Each app is
built with no `base_path` (the stage `/stage/`, Signal's rig `/signal/`, the
engine `/engine/`), so a site is the output folder served as it is:

1. **Every path** that isn't a file is the app's `index.html`, not a redirect
   (`/home`, `/editor`, `/setlists/<id>`, `/auth/callback`,
   a share link `/s/<org>/<token>`), except under `/assets/`, `/stage/`,
   `/engine/`, `/signal/` and `/_site/`, where a file that isn't there is a 404
   (a missing optional JSON must not come back as HTML). The headers Studio needs
   for its shared memory and worklet on every page
   (`Cross-Origin-Opener-Policy: same-origin`,
   `Cross-Origin-Embedder-Policy: require-corp`), `.wasm` as
   `application/wasm`, ranges, the `.br` files sent as they are.
2. Drive's API on the same origin, at `/studio/api` (HTTP and the sync's
   WebSocket), proxied to the Drive node as Studio's site does
   (infra `modules/services/studio-web.nix`): a call to another origin
   would need CORP/CORS answers under COEP.
3. Beside `index.html`, a `config.json`:
   `{"drive": "/studio/api", "callback": "/auth/callback"}`. Without one the
   page shows the made-up library.
4. **fts-auth**: `https://<app>.fasttrackstudio.app/auth/callback` in the
   `drive` client's redirect URIs, and the three origins in
   `AUTH_CORS_ORIGINS` (infra `hosts/architect-vps/_data/`). The sign-in is
   per origin: the tokens' `localStorage` key and `drive_token` cookie are
   the subdomain's own, so signing in to one app does not sign in to the
   others (the issuer's own session makes the next one a click).
   Session's page has a second sign-in, for the person's own computers
   ([`devices-and-modes.md`](devices-and-modes.md), section 12), with the
   issuer's `session` client: only on `https://session.fasttrackstudio.app`,
   or at the server a `config.json` names in `account` (`""`: nowhere).
5. Ignition's `stage/` with the venue's data: from Drive (`?org=`) when
   the org's `Studio/Lighting/` has it, else the copy beside it.

**The app's routes.** The page never rewrites its own address; it reads it once
when it opens (`opening::parse`): `/home` is the app's home, named (so is every
place the app has: `/setlists`, and its own: Session's `/sessions`, Ignition's
`/shows`, Signal's `/rig`, the old `/signal` still naming the rig; a place of
another app's opens Home, with a line saying which app has it),
`/setlists/<id>` opens a setlist by
id or name, `/setlists/<id>/<tab>` one of its tabs, `/s/<org>/<token>` a share
link, and the query's words (`?tab=lyrics&song=2`) have the last word. Any other
path opens Home. Wherever the app sends someone "home" (the sign-in's return
when it began on the callback itself) it goes to `browser::home()`, `/home` on a
domain of its own and `<base>/` for Studio's `/studio/`. The
stage's frame is an absolute path (`/stage/index.html`), so it loads from a deep link.

`APPS_LIVE='https://{app}.fasttrackstudio.app' node tests/web/apps-check.mjs - <shots>`
walks the deployed sites: the same pass as `just web-apps-check`, plus the
app on `/`, `/home` and deep links, the 404s, the headers,
`config.json`, Drive's API, Sign in going to the issuer with the app's callback,
and the issuer's answer coming back to the same app (that the issuer has the
callback registered is read from its config: signed out, it checks
`redirect_uri` only after login).

**The public demo** (owner, 2026-12-11; `/demo` on every app, no sign-in).
A **live sandbox session**: everyone who opens `/demo`, on any of the three
apps, joins the same session over Drive's `/sync` (the one the apps use between
devices), so a press of play, a moved playhead, an edit to a chart, a lighting
item or a patch is seen by all the others as it happens, and Session and Ignition
follow each other's transport. Nothing is built into the apps: the demo is pulled
live from Drive like any library, and the only thing a site holds is **one value**
in its `config.json`: `"demo": {"space": "<space>", "api": "/demo/api"}` (or the bare
space name, the deploy's own API then), the Drive space of the sandbox and where its
API is. `/demo/api` is the Drive node on the VPS that holds the sandbox (infra:
`services.drive.sandbox`, `services.web-apps.demo`), whichever node `/studio/api` goes
to; a visitor's own sign-in is never sent to it (`WebDrive::anonymous`).

- **No second copy.** The sandbox space (Drive node: `--sandbox`, `sandbox.json`:
  `space`, `from`, `setlist`) is a *volatile fork in the node's memory* of the real
  documents of one setlist and its songs: the same tree entries, the same
  content-addressed blobs (audio and media are never edited, so they are read
  where they are). Edits, and the few blobs an edit uploads, live in that layer
  only and are **never written back to the stored documents or the persistent
  blob store**; the owner's files stay byte-identical. Every 5 minutes the layer is
  thrown away and re-seeded from the stored original (the node's own schedule, and
  a systemd timer in infra calling the node's local `POST /sandbox/reset`); every page
  sees the epoch change in `GET /studio/api/sandbox/status` and reloads cleanly.
- **On the page** (`apps/studio-web/src/demo.rs`): `opening::parse` reads the path
  `/demo` and ignores every word that would point elsewhere (`share`, `org`,
  `fixture`, `follow`, `device`, the stage's `lights=`); `open()` joins the space with
  no sign-in; the transport is shared as **presence** in the sandbox's tree (never
  stored): whoever presses moves everyone, each page's own player (the clock, or
  the web audio engine in Session's modes) follows; a banner reads "Demo — live,
  shared with everyone here · 3 here · resets in 3:12 · Changes aren't kept", its
  countdown on the **node's** clock (offset taken from each status), so it matches the
  timer. Ignition has no DMX or other output on the web, demo or not.
- **Guardrails** (in Drive's node, `docs/` there): a guest is a member of the
  sandbox space only, with an allowlist (tree, files, signed media for the space,
  its `/sync` documents except the registry); no share or grant can be made, no other
  org is reachable, uploads are capped per blob and in total and held in memory,
  per-IP rate and connection limits. Abuse is bounded by the reset.
- **Off in one step**: `touch <drive data dir>/sandbox.off` on the VPS ends it at
  once (guests are refused, open pages reload to "The demo is switched off right
  now"); `rm` turns it back on. To remove it for good, delete `"demo"` from each
  site's `config.json` (infra) and drop `--sandbox`.
- **Swapping the content**: change `setlist` (and `from`) in `sandbox.json`, or
  update the stored documents themselves, then reset: no rebuild of any app.
- **The content** is a small library of its own, never the owner's: a recital's setlist and
  eighteen songs (sessions and charts, a few MB each), each with its **reference proxy**
  and its light show (`Ignition/Recital 2026.ignition`, named by the session's `light-show` line)
  (`Media/Proxies/Reference.ogg`, the compressed reference Studio makes), about 130 MB in
  all, made by `tests/web/demo-library.py` from a read-only copy and put into a space of
  its own on the Drive node (`from` in `sandbox.json`) with `drive put`. The session's
  reference track plays that proxy; the stems and multitracks are not copied (the sessions
  still name them, from the song's Media folder), and the fork leaves out any file over
  `max_file_bytes`, so a guest can have a proxy signed and read it by range and nothing else.
  The audio is third-party recordings' reference: **replace it with proper demo content before
  any public launch.**

**Not yet**: wasm-split for Session; the stage's WebGL2 fallback (WebGPU
only, as in Studio); the transition to crates of their own (an assembly
and a ui crate per app, not studio-web's shell), which also takes away
the three layout exceptions this adds (`<app>-web → studio-web`, app on
app) and the recompile counts they raise (`lighting-item-preview`,
`lighting-lane`, `song-base`, `timeline-lanes`, `web-drive-access`, by
the three new apps each).

## Where it stands, and the order

**Now (rw/apps-split):** everything still lives in `apps/studio`'s library
(the combined Studio, kept as the show's fallback). The Ignition app for
Saturday (2026-12-12) is a thin binary over that library with Ignition's
launch profile (`studio::launch::main_as(Product::Ignition)`): the recital's
sessions and sidecars loaded, each song's reference heard (reference mode, the reference monitor), its
timeline locked to Ableton through the link (Ableton as the source of the session's transport,
today the engine's `transport_link`), the busk, sACN, the stage, the lights
link. Its one layout exception, `ignition → studio` (app on app), is the
transition, listed by `cargo xtask layout`.

The Session app is the same kind of binary (`apps/session`, package
`session-app` since the contract crate is `session`; `Product::Session`):
every place but the rigs, the pill's Overview and Session sets, track
audio, and the **show link** hosted (`features/session/transport-link/show-link`,
the first cut of the shared transport, see One shared session). Session publishes a `Cue` (the
setlist entry and a `ShowPosition` stamped in its clock) on a change, at
most every 20 ms, and every 250 ms regardless, over a `lan-carrier` relay
on `STUDIO_SHOW_PORT` (47711) behind `<data>/studio/show-link.pass`.
Ignition started with `--follow-session <host>[:port]` (`--session-pass`,
or `STUDIO_SHOW_PASS`, else this machine's pass) dials it, keeps the
clock offset from its pings, and steers its own engine with
`show_link::steer`: the song first, then play or stop, a seek when out by
more than 40 ms playing or 5 ms stopped. It replaces `--follow-ableton`
for that launch. `apps/session/tests/integration/follow.rs` runs both headless on the
recital (each with its own library copy: a song open in one holds its
history's lock).

Order (owner, 2026-12-10):
1. **Done:** the Ignition desktop app for Saturday (headless tests on both
   show forms, notarized, staged on Voyager); iOS Ignition in the
   Simulator; the Session app on desktop with the first cut of the shared
   transport (`show-link`, `apps/session/tests/integration/follow.rs`).
2. The App Store Connect records and icons: each app's existing record
   (`app.fasttrackstudio.{ignition,session,signal}`), its icons, in its
   Dioxus.toml for iOS and macOS.
3. TestFlight, internal groups only: Ignition iOS, then Session iOS once
   proven in the Simulator, then Signal.
4. Signal as a proper small-crate app: its core behind the contract, its
   rig and pages, an assembly per platform; desktop, then inside Session
   (the in-process hosting), then iOS; the remote hosting through the
   shared session.
5. The crate extraction around the shared session: the base (`song-base`
   and its document), the transport as session state (show-link folded
   into `session-link` and `transport-sync`), each app's domain in its own
   feature crates, an assembly per app and platform; Ignition and Session
   off the `studio` crate. The layout count reported as it drops (489 →
   492 with Session; 444 before the split).
6. Web for all three, from each assembly's `web` feature. **First cut
   done** (see Web above): each a thin binary over studio-web's shell;
   the assemblies' `web` features come with step 5.
