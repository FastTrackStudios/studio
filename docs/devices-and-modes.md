# Devices and modes

How Studio runs a show over one or several machines: what opening a setlist
loads, how much engine a device runs (its **mode**), which machine does which
job (its **roles**), how one controller, such as a phone, drives all of them
at once, and what happens when a machine drops. Every product needs this
(Session, Signal and Ignition, plus anything added later), so it is a Studio
doc, not a proposal for one product.

**Status: mostly designed, little built.** Each section says what exists
today, with file paths; **(built)** marks what this design has landed.
Anything marked **(guess)** is a proposal that still needs the owner's
decision. The owner's decisions themselves are not marked: those are the
flow, the four modes, load on demand, several machines per show, the Devices
view, one phone controlling every machine, and the decisions in section 10.

---

## 1. Words

| Word | Meaning |
|---|---|
| **Device** | One running Studio: a desktop app, a phone, a browser tab, or a headless engine. It has a name the user can read ("voyager", "Cody's phone") and a key that stays the same between runs. |
| **Show** | The devices working one event or setlist together. A show can be a single device on its own. |
| **Role** | A job in a show: **Tracks** (plays the set's audio and video), **Signal** (runs the guitar or bass rig), **Lights** (sends DMX) and **Control** (drives the others and makes no sound). One device can hold several roles. Each of Tracks, Signal and Lights has at most one holder. Any number of devices can hold Control. |
| **Mode** | How much engine *this* device runs: **Control · Synced · Follow · Full**. Each device has its own mode, chosen on the Session page. |
| **Loaded set** | The setlist this device has open to play. It is separate from what the user is browsing. |
| **Holder** | The device that holds a role right now. |

Code names **(guess)**: `ShowRole` for the role type, because `session::Role`
(Leader · Member · Guest, `features/session/session/session/src/lib.rs:101`)
and `transport_link::Role` already exist and mean other things. A session's
Leader/Member/Guest still decides what a *person* may do. A ShowRole decides
what a *device* does.

---

## 2. What exists and what's missing

| Piece | Exists today | Missing |
|---|---|---|
| Carrier contract | `features/session/carriers/carrier/src/lib.rs`: `Carrier` (send to a peer or to everyone, receive events), `Network` (share/connect), `Invite` (pass hidden in `Debug`), `Connection` (Alone · Sharing · Joined: **one** connection), `ConnectionStatus`, `Standing` (what a guest may do) | Per-peer health and latency. More than one connection at a time. |
| Local carriers | `loopback-carrier` (127.0.0.1 relay), `socket-carrier` (Unix socket, `0600` folder, same-user check, 32-byte pass handed over by a ticket file: `door.rs`, `relay.rs`, `network.rs`), `carrier-fake` | |
| Between machines **(built)** | `iroh-carrier`: the session's document between a person's computers, their phones and those with a link, straight where it can be and else through our relay (section 11, protocol `fts/session/document/1`). `web-carrier`: a page into a LAN relay over a WebSocket. `drive-carrier`: Keyflow's charts, over a document on Drive. | A show's links (section 6): one to each device of the show. |
| LAN carrier **(built)** | `features/session/carriers/lan-carrier`: a TCP relay one machine hosts (port 47710) and peers that join it with a **pass** (12 Crockford characters, `XXXX-XXXX-XXXX`, kept `0600`). The door is a challenge both ways (keyed BLAKE3 from the pass; a relay that doesn't know the pass is caught too), and every frame carries a seal over its direction and sequence. `Reach::Lan` (default) answers only private, loopback, link-local and Tailscale addresses. Pings every second; 3 s of silence drops a peer. `Link` rejoins with backoff (0.5/1/2/5 s) and stops on a wrong pass. Tests: conformance, wrong pass, impostor relay, LAN-only, rejoin after a cut and after a relay restart. | Encryption (frames are sealed, not hidden). More than one show on a relay. |
| Who can reach what **(built)** | [`features/session/SECURITY.md`](../features/session/SECURITY.md): each way in, who is let in, who else can read it, and the test that keeps it so | |
| Conformance | `carrier-conformance` (`suite!`): delivery to the right peer, join/leave heard, too-large refused | Tests for the new things: reconnect, a peer silently lost, latency reported. |
| Session host | `features/session/session/session-host/src/lib.rs`: one device's copy of the document on **one** `Link`, presence heartbeat, `PRESENCE_TIMEOUT_MS` = 6 s (`session/src/lib.rs:57`), `DeviceKind` Desktop · Browser · Phone · Engine | Show roles. Routing commands to another device. |
| Transport modes | `apps/studio/src/link_mode.rs`: Local · Follow Ableton · Remote Ableton · Detached, plus a Reference toggle (`setlist::Hearing`). `transport-link` (`Source::Studio`, `Lock`, `Following`), `transport-sync` (clock estimate, drift correction, `Follower`), `ableton-remote`. **(built)** The four modes as a value, `launcher_model::device_mode::DeviceMode`, read from today's selector by `link_mode::device_mode` | The Control and Synced modes running, and the switch on screen. Following another Studio over the network: `Source::Studio` is a value that no carrier carries yet. |
| Reference audio | Engine reference mode: `Hearing::Reference` loads only each song's reference tracks (`apps/studio/engine-assembly/src/tests/reference_mode.rs`). The choice is saved with the setlist. | Being used as the Synced mode's sound. |
| Opening a setlist | `apps/studio/src/launcher.rs` `play_setlist` → `PerformAction::OpenSetlist` (loads the song **into the engine**). **(built)** Loaded vs Browsing: `launcher_model::loaded` (`Loaded`, `browse`, `play`), used by `launcher::browse_song` and `launcher::play_from`. Looking at another set's chart, lyrics or pages reads it from its files; the song playing isn't moved; only a play press replaces the loaded set; a recent project pressed while a set is loaded is shown, and its page's Play opens it. `leave_setlist` now runs only on an explicit project open. | A light open that loads no engine: with nothing loaded, the first set looked at still opens in the engine. |
| Signal | `apps/studio/src/signal_live.rs`: the rig is a track on Studio's own engine. **(built)** Signal starts as a controller: the Signal Live screenset shows the planned profile unplugged with **Load rig**; `Rig::load` puts the rig on the engine, `Rig::unload` takes the track Load added out again (`apps/studio/src/screen.rs`, `SignalLiveOn`). `studio signal` presses Load at launch. Sidebar: `features/signal/performance/signal-live-view/src/tablet/sidebar.rs`. | Load and the profile choice in the Signal tab's sidebar (today the bar over the screen). Signal as a controller of a rig on another machine. |
| Ignition / DMX | `features/lighting/dmx-out/*`: outputs (sACN, Art-Net, USB), a rate limiter, and the `dmx-outlet` processor, which holds the last frame on stop (`OnStop::Hold`). `stage-link/src/route.rs` routes universes to the 3D viewer. | Sending DMX only from the Lights device. Running the visualizer everywhere else. |
| Events and venues | `features/setlists/setlists/setlist/src/event.rs:111` `Event` with `venue: VenueRef` ("the venue owns its rig and rooms"). | A place to keep the show's device map. |
| Devices UI | `apps/studio/src/devices.rs` is the MIDI and control-surface tick (it has nothing to do with this doc's devices). | A Devices view, health chips, and the mode switch. |

---

## 3. State model

Each device keeps four separate pieces of state. Each piece is a plain value
with its own actions and rule, written the way `Connection::apply` is
**(guess at the shapes)**.

```text
Device ─┬─ Loaded       what this device has open to play
        ├─ Browsing     what it is looking at (never unloads Loaded)
        ├─ Mode         Control | Synced | Follow | Full      (this device only)
        ├─ Products     which heavy parts are loaded here
        └─ Show         the devices, their roles, and one link per device
```

**Loaded.** `None`, or `{ setlist, entry, song }`. Opening a setlist sets
it, and opening a *different* setlist replaces it. Nothing else changes it:
browsing other songs, other setlists, Home or a project's page leaves it
alone. (Pressing Play on a project opens that project in the engine, which
today holds one thing, so it closes the set; a recent project pressed while
a set is loaded only shows the project's page.) A song of a set pressed
into the app's own view (Session's arrangement, Ignition's lights) is opened,
in place of a project or another set, unless something is playing. **(Built on one device:**
`launcher_model::loaded`, `Loaded` = Nothing · Project · Set, with `browse`
and `play`.**)** Because Loaded is part of the show, opening a setlist on one device
moves the whole show to it. The person needs Leader or Member to do that
(`Session::allows`).

**Browsing.** Where the screen is: the launcher's `Where`/`Tab`
(`features/places/launcher/launcher-model/src/navigation.rs`). It reads light
data (charts, lyrics, notes, comments) from the files or the document. It
never loads into the engine.

**Mode.** Each device has its own mode. Changing it never changes Loaded, the
roles, or Signal and Ignition. The table shows what each mode loads:

| Mode | Audio engine | Sound | Transport |
|---|---|---|---|
| **Control** | none: no audio device opened | none | drives the Tracks holder's transport |
| **Synced** | small engine: references only (`Hearing::Reference`) | the set's references | follows the show's clock (see below) |
| **Follow** | as Full, or as Synced if references are chosen | as chosen | follows Ableton (today's Follow Ableton) |
| **Full** | whole audio and video engine | the stems | its own transport, or leads the show |

**Synced** (decided by default; the owner hasn't objected) plays the
references, kept in time with the show's clock. That clock is the Tracks
holder's transport when the show has one (via `transport-sync`'s `Follower`
with `Source::Studio`), and the device's own clock when it doesn't. A
listener at home and a singer's in-ear monitor at the gig use the same mode.

**Remote Ableton and Detached are settings inside the other modes, not modes
of their own** (owner). Today's link modes map onto the new ones like this
**(built** as `DeviceMode::from_link` and `DeviceMode::link`**)**:

- Local → Full.
- Follow Ableton → Follow.
- Remote Ableton → Follow, with "control Ableton" on (`control_ableton`).
- Detached → Full, with "keep the Ableton link" on (`keep_ableton_link`).
- The Reference toggle stays in the Follow and Full menus (`reference`).

**Products.** `signal: Off | Controller | Rig(profile)` and `ignition: bool`.

- **(built on one machine)** Signal becomes `Controller` when its tab is first opened. That loads only
  the sidebar and view state, which mirror the Signal holder. It becomes
  `Rig(profile)` only when the user picks a rig and presses Load in the Signal
  tab. A device with a loaded rig takes the Signal role, or offers to if
  another device holds it.
- Ignition becomes `true` the first time its tab opens. It always loads
  everything (desk, stage, library, visualizer). Only the Lights holder's
  `dmx-out` outputs are enabled. On every other device, the universes go only
  to the visualizer (`stage-link` route).
- Nothing in Products is saved per setlist. A device starts with
  `Off`/`false`.

**Show.** This is the device map, kept the same way on every member:

```text
Show {
  id,
  devices: [ { key, name, kind, roles: {Tracks?, Signal?, Lights?, Control?},
               last_address, last_seen } ],
  holders: { Tracks: key?, Signal: key?, Lights: key? }   // plus a term number each
}
Links (this device only, never saved):
  { key → Link { state: Connecting | Up | Late | Lost, rtt_ms, clock_offset_us, since } }
```

`Links` holds **one entry per device**, all at the same time. A phone running
the show has three links up (to the tracks, Signal and lights machines), each
with its own health. Nothing is ever "the" connection.

---

## 4. User flows

**Web listener.** Opens a shared link in a browser and lands on the setlist's
Overview. Charts, lyrics and notes arrive as light data. Play streams the
reference or mix audio. The browser runs no engine; if one is needed for
timing, it is the Synced mode's smallest form, an HTML audio element in time
with the song's markers **(guess)**. The Signal and Ignition tabs are never
opened, so neither loads. The listener is a Guest: no roles, no link to the
gig's machines. The audio comes from the files' server, not from a live
device **(guess)**.

**Reviewer.** The same as the listener, plus comments on a mix. A comment is
document data (session-host). The reviewer can open Session's Mixer to look,
which needs no engine. Hearing the actual mix needs Full mode on a desktop.

**Phone controlling a show.** The phone opens the event's setlist and is in.
It finds the show's devices (from the device map or the invite) and opens a
link to each one. It sets Session → Control.

- The Session set's pages (arrangement, mixer, FX) act on the **Tracks**
  holder.
- Signal · Switches · Macros act on the **Signal** holder. Its Signal tab is a
  controller.
- Ignition · Macros · Looks run the visualizer **on the phone**, and every
  press goes to the **Lights** holder.
- Overview, Teams, Chart and Lyrics stay on the phone.

The person never picks a machine, because each set's pages already know their
role. Each set's first tab shows its holder:
"Tracks · ops-mac ● 4 ms", "Signal · pedalboard ● 9 ms",
"Lights · voyager ● 12 ms".

**Three-machine gig.**

1. At soundcheck someone opens the Devices view on any device and gives out
   roles: ops-mac Tracks (Full), the pedalboard PC Signal (Rig: "Worship Bass"
   loaded from its Signal tab), voyager Lights.
2. The device map is saved with the event.
3. At the gig each machine opens the event's setlist. They find each other,
   recognise each other's keys, and take back their roles without anyone
   asking.
4. Tracks' transport is the show's clock. Lights runs timeline cues against
   it, and Signal changes patches per song from it.

**A machine drops mid-song.** Section 7 covers each case. In short:

- The music keeps going wherever it is still produced.
- The lights hold.
- The rig keeps sounding.
- Every device shows the dropped role red: "Lights · voyager ● lost 4 s".
- Another device can take the role from the Devices view, or from the red
  chip itself. Taking it asks once. **A dropped role is taken over only by a
  press, never automatically** (owner).

---

## 5. UI in words (dark Console style)

**Mode switch.** In the Session page's top-right toolbar. On desktop it is a
four-part segmented control: Control · Synced · Follow · Full. On the phone it
is one toolbar button showing the mode's name with a dot. Tapping it opens a
sheet with four rows: name, one line on what it runs ("No sound — drives the
others"), and a check on the current row. Follow's and Full's rows open the
settings that today's `link_mode.rs` menu holds: the Ableton link, the
Reference toggle, and the health numbers. Switching to Full while the set
plays asks first, because loading stems can glitch. Ignition and Signal pages
never show the switch.

**Health chip.** A small pill in each set's first tab heading, or in the
toolbar on the phone: role name, device name, dot (green, amber, red, grey,
as in `link_mode::dot`) and round-trip time. A device that holds the role
itself shows "Lights · this device". Tapping the chip opens the Devices view,
scrolled to that device.

**Devices view.** Opened from More, from any chip, or from Home's settings.
One row per device:

- name and kind icon
- role chips
- mode
- dot and ms
- "last seen 12 s ago" when lost

Tapping a row shows its actions:

- **Reconnect**
- **Give role…**: pick a role, pick a device
- **Take over** a role on this device: only roles this device can do, so
  Lights needs a DMX output and Signal needs a rig
- **Rename**
- **Forget**

"+ Invite device" sits in the app shell's top-right toolbar, never in the
round button. It shows the show's invite as text and a QR code. The list
shows the show's remembered devices, including those not here today.

---

## 6. Network

Three links are built, each for what it's for:

| Link | Between | Reaches | Crate |
|---|---|---|---|
| **iroh** | the computers, phones and browsers of one person, and those they let in (section 11) | anywhere; straight where it can be, else through a relay | `iroh-carrier`, `home-link`, `sound-link` |
| **LAN relay** | the lights machine and its phones and pages (below) | one network, or a private one such as Tailscale | `lan-carrier`, `web-carrier` |
| **Drive** | everyone with a chart open in Keyflow | wherever Drive is | `drive-carrier` |

A browser has no UDP, so its iroh endpoint reaches a computer through the relay,
always; the page says "Relay" where another says "Direct". It's the same line
otherwise, encrypted from end to end: the relay carries it and can't read it.
Both ways were measured, straight and through the relay ([`PERF.md`](../PERF.md),
"Sound to another machine"), and the browser's was tried in Chrome and WebKit
(section 11, "The same in a browser").

**The lights' `lan-carrier`.** The phone's Ignition drives the lights machine
over it. It was built before iroh was in the workspace: a small TCP relay behind
the `Carrier` trait, LAN-only by default, with a pass instead of device keys. Over it,
`features/lighting/ignition/ignition-link` carries Ignition: presses
(`BuskPress`) and light asks go up, and the busk and the phone's desk come back
(on change, at most every 50 ms, and every second regardless). Pings measure
the round trip and the clock offset.

- **Lights machine.** A desktop Studio with its own engine (not a joined
  window, not headless) hosts it from launch to quit, whatever its window
  shows: Home, the Venue screenset the recital launcher opens, a session,
  with or without an Ignition tab, and across song changes
  (`apps/studio/src/lights_link.rs`, served from the window's root by
  `lights_busk::use_window_ignition`). One host per Studio: the first
  window serves it, another takes over if that one closes. The busk a phone
  presses is the window's one busk, the one the Console presses, so a
  change on either shows on both. Port `STUDIO_LIGHTS_PORT` (default
  47710). The pass is kept in `<data dir>/studio/lights-link.pass`.
- **Its chip and setting.** The window bar shows a "Lights link" chip
  beside the mode selector on every screenset ("Phone pass …", then
  "… · 1 phone"; "Phone link off"; red "Phone link down" when the port is
  taken). The Console's chip says the same. Pressing the bar's chip opens
  its menu: pass, port, phones, and "Turn the phone link off/on". The
  setting is on unless turned off; off is kept as
  `<data dir>/studio/lights-link.off` (delete it to turn it back on), and
  `STUDIO_LIGHTS_LINK=0` turns it off for one launch.
- **macOS: allow incoming connections once, at launch.** Studio opens the
  link before its window appears, so with the macOS firewall on, "Do you
  want the application “Studio” to accept incoming network connections?"
  shows while the splash is up, never mid-show. Press **Allow**. macOS keys
  the answer to the app's signature. Builds from `just bundle-macos` are
  Developer ID signed, so the answer carries over to later builds. An
  ad-hoc or unsigned build gets a new signature each time and asks again
  after each install, so answer it at the first launch after installing,
  before the show. To allow a build without the prompt, run:
  `sudo /usr/libexec/ApplicationFirewall/socketfilterfw --add /Applications/Studio.app && sudo /usr/libexec/ApplicationFirewall/socketfilterfw --unblockapp /Applications/Studio.app`.
  A link turned on mid-show from the chip's menu can ask then, if the build
  was never allowed. Pressing Deny means no phone can reach it: allow Studio
  in System Settings → Network → Firewall → Options. The app isn't
  sandboxed, so listening needs no entitlement. The local-network usage
  string (`apps/studio/bundle/Info.plist.in`) names the phone link.
- **Phone.** The Ignition tab is the Console, sending through the link
  (`apps/studio-ios/src/link.rs`). Its chip reads "Lights · voyager ● 12 ms"
  (amber when late, red when lost or the pass is wrong); tapping it opens the
  connect sheet: the machine's name and the pass, remembered in
  `<Documents>/.lights-link`.
- **The show on the phone.** `just bundle-ios device` (scripts/bundle/ios.sh) takes
  `LIBRARY=<folder>` (a copy of a Studio data folder's `Songs/` and
  `Setlists/`, e.g. `rsync -a voyager:/Volumes/dev-drive/studio-data/recital/
  /tmp/recital/`, read only) and bundles each song's `.song`, `.session` and
  analysis, light shows and reference proxies: the factory library. Each
  launch whose bundle differs from the one the phone's record (`.bundled`)
  says (a new install, another build, an update cut short) makes every
  factory file the bundle's, copying only what changed; a factory file the
  phone edited is replaced, its copy kept beside it as
  `<name>.user-<stamp>`; factory files the bundle dropped are removed. What
  isn't factory (the person's songs, setlists, effects) is never touched
  (`library::refresh_bundled`). `VENUE=<folder>` replaces the
  stage's venue (default `room138-cbu`). Later changes go over Finder's file
  sharing (drag `Songs`/`Setlists` into the app's Documents).
- **The phone plays and edits the set itself.** iOS runs no second process,
  so the phone runs Studio's engine (`studio-engine`, the desktop's) in the
  app (`apps/studio-ios/src/engine.rs`), loaded on demand: nothing starts
  until a press plays the set, a Session tab opens or Signal's Load is
  pressed. It plays locally by default, the set heard by its references
  with its own transport (Listen, Play the set, the guide, a section's
  skip, the song bar on Chart and Lyrics). The Session tabs open the song in
  it and edit as on desktop (the desktop's arrangement, mixer, effect chain
  and MIDI editor, through `view-shell`; saved to the song's `.session`).
  The Signal tabs show the profile unplugged until Load, which starts the
  engine again with an input (the microphone or an interface; the audio
  session switched to play and record) and plays the rig on a track of its
  own. The audio session is Playback, with background audio. Which page
  each tab shows is one table, `launcher_model::phone_page::PhonePage`, that
  desktop Home and the phone both route by (an app that doesn't draw a new
  tab doesn't compile). With LIBRARY, the bundle also encodes each song's
  reference audio as an AAC proxy (`Proxies/<n>.m4a` in its folder; the
  copied session points at it, `library-proxies`; `MEDIA_MAP=<from>=<to>`
  when the audio is elsewhere on the Mac). Other tracks' audio stays off the
  phone: in Stems a song sounds only what's there. Drive's synced proxies
  (docs/web.md) replace the bundled ones later, under the same names.
- **Song cues.** The Console's masters page sets how the programmed show and
  the busk share the lights: **All** (the song's next press takes back a
  column the busk holds), **Hits** (only hit cues take it back), **Off** (the
  busk keeps what it holds until released). **Back to song** lets go of
  everything at once: talking off, look and holds cleared, auto off, cues back
  to All. (`launcher_model::busk::SongCues`, `playback::Live::locks_for`.)
  In the engine, Song cues work as column locks (`playback.lock_column`).
  The window sends them after each of the busk's drives, phone or Console,
  and they reach the engine's desk (tests/lights_link.rs reads them back).
  A locked column's hold never ends, so the song's **presses** on that
  column are cut (`desk_items::played`). Song clips that aren't presses (cue
  clips, lanes aimed at groups rather than desk columns) are not governed by
  Song cues: they keep playing under the busk's item. Colour and position
  come from the busk, but a song cue's dimmer can still show through. A show
  meant to be busked over is written as presses (`desk_items::unreachable`
  lists what isn't).
- **STOP and Play.** Play lets go of a freeze in the engine
  (`let_freeze_go_on_play`). The window's busk clock sees the transport
  start and lets go of STOP and STOP GROOVE too (`Busk::transport_started`).
  The Console and the phone then show them released, and STOP GROOVE's ring
  or a queued STOP settle can't freeze the stage again after Play.
- **The lights never wait on the phone.** A dropped phone changes nothing on
  the lights machine: the busk keeps its state, and the phone rejoins on its
  own.

**Show links between Studios (planned).** They go over the endpoint each device
has already (`fts/session/…`, one a device, section 11): **one direct connection
to each other device**, with commands and a latency per device. A show has 2 to
8 devices, so there's no gossip.

The carrier contract gains **(guess)**:

- `fn health(&self) -> Vec<(PeerId, PeerHealth)>`, with round-trip time,
  last-heard time, and Up/Late/Lost.
- A reconnect that keeps the same `PeerId` for the same key.

Today's `Connection` (one of Alone · Sharing · Joined) stays as a session's
document link. A show's links are a map.

**Security.**

- **Each device keeps one key for good** (**built**: `device.key` in Studio's
  data folder, `0600`), unlike old Studio's key per share. Its public key is its
  identity in the device map.
- **Invite = pass.** `fts-show:<endpoint id>/<show id>/<pass>`. The pass is 32
  random bytes, kept as `socket-carrier`'s door keeps it: never logged, hidden
  in `Debug`. It works **once per device**: it admits a device to the show,
  and from then on the device's key is what lets it back in. **It lasts
  until revoked** (decided by default; the owner hasn't objected).
- **Who may do what.** Device keys admit machines. The session's
  Leader/Member/Guest admits people. A Guest's device can listen and read but
  holds no role and sends no commands. Taking over a role needs Member or
  Leader.
- **Forget** removes a key from the map and drops its links. That device
  needs a new invite.

**LAN vs relay.**

- **Gigs are LAN-only by default, with a relay as an option** (decided by
  default; the owner hasn't objected).
- At a gig the default is `Reach::Local`: direct addresses only, found by mDNS
  on the LAN (iroh's local discovery, feature name to check) and by the
  addresses saved in the device map. No outside server is contacted.
- `Reach::Internet` uses the relay. It is for a remote reviewer, a controller
  off-site, or a network that blocks direct connections. Each show has a
  switch in Devices for it, plus an optional self-hosted relay URL.
- The OTLP tunnel and the rehearsal setup stay as they are.

**Browsers.** One of a person's own is a device as any other (section 11, "The
same in a browser"). A page of the lights machine is a peer of its LAN relay
(`web-carrier`). Web listeners don't join the show's links at all (section 4).

---

## 7. Routing and failover

**Routing.** Every action is already named by its product. The router decides
where it runs:

| Actions | Go to |
|---|---|
| transport, setlist perform (`PerformAction`), arrangement, mixer, session FX | the **Tracks** holder |
| Signal rig, switches, macros, patch | the **Signal** holder |
| Ignition looks, cues, FX, DMX outputs | the **Lights** holder (it also runs on the sender for its visualizer) |
| charts, lyrics, notes, comments, setlist edits | the document (session-host sync), no holder |
| mode, browsing | this device only |

The router follows these rules:

1. **Run locally** when this device holds the role.
2. **Send** to the holder when another device holds it.
3. **Refuse** with a typed error ("No device has Lights. Take it?") when
   nobody holds it.

The holder is the authority for its role's live state. It sends that state
back, and every controller's page shows what it hears, so two phones never
show different things. A sent command shows as waiting until the holder
answers. The UI never pretends it happened **(guess)**. Each step's cost (one
round trip) shows in the chip.

**Clock.** The Tracks holder's transport is the show's clock. Followers use
`transport-sync`'s `ClockEstimator` over their link, and the `Follower`
corrects drift. Lights and Signal follow it for song changes and timeline
cues.

What a follower is told is of the moment the host stamped it, not of when it
arrives: a message overtaken on the way by a later one is dropped
(`show_link::STALE_MS`), so nothing late takes the song back. Out to other
gear, the clock stays even over a set's landings (`midi-sync`'s
`the_clock_stays_even_over_a_sets_landings`), and a song with its own timecode
(`setlist.set_entry_timecode`, `01:00:00:00`) starts there whenever it's
played. **(built)**

**When a link is lost** (no answer for 2 s **(guess)**, much shorter than
presence's 6 s):

| What dropped | What keeps going |
|---|---|
| A controller (phone) | Everything. Holders run without it. |
| Tracks | Its own audio keeps playing on that machine if the machine is alive and only the network failed. Lights' and Signal's transport lock goes to `Lock::Riding`: they keep running on the last known tempo and position until the song ends, then hold. A device in Synced keeps playing its references. |
| Lights | The DMX output holds its last frame. If the Lights machine is alive, it keeps running the show against its last clock (`Riding`). If it is dead, the nodes hold the last frame, which sACN/Art-Net nodes usually do **(guess)**. |
| Signal | The rig is local audio, so it keeps sounding on its machine. Only remote control is lost. |

**Taking over a role.** The rules:

- **Only on a press, never automatically** (owner): a dropped role stays red
  until someone takes it.
- Any device that can do the role may take it: a Member presses **Take over**
  in Devices.
- If the old holder is still Up, it hands the role over, which lets a show
  move Lights from a laptop to a desk without a gap.
- If the old holder is Lost, the role is taken with no handover.
- Each role has a **term number**. Taking a role raises it. A device that
  returns with an older term becomes a standby and doesn't take the role back
  by itself. This stops two machines both sending DMX.
- A Lights standby sends nothing on DMX.
- **Planned (a later goal, owner): full redundancy**, such as a hot standby
  for lights sending at a lower sACN priority, so a dropped Lights holder is
  covered without a gap. Not in the first steps.
- **A backup for the computer that plays the set (built, #1050).** A second
  Session stands by (`standby.stand_by`, the Show page's Backup computer, or
  `--standby-for <host>`): it follows the show link to the same song and place,
  makes the queued moves itself on the same bar, and keeps its MIDI, clock,
  patches and DMX in. **Take over** opens them, puts the synths on the song's
  patches and starts the clock again; nothing playing moves. Taking over once
  Main has been quiet for a while is off until it's turned on
  (`standby.set_policy`), by the rule above. It's given back only by hand,
  stopped, and to a Main that's heard. Songs that aren't the same on both are
  said, not refused. For a hardware switcher, the computer with the show can
  send a steady tone to an output of its own (`tone`): it stops with the sound.
  Recording, stems muted by hand and the pad aren't mirrored, and what follows
  Main (Lights, Signal) isn't told to follow the backup.
- A new Tracks holder starts where the show's clock says the song is, at the
  next bar **(guess)**.

**Reconnect.** Each link retries in the background with backoff (0.5 s, then
1 s, 2 s, up to 5 s) to the device's last address and through discovery.
Reconnect in Devices forces an attempt now. When a device returns it gets the
document by version exchange (session-host already does this) and the role
holders' live state.

---

## 8. Persistence

| What | Where |
|---|---|
| This device's key and name | Studio's data folder, `0600` |
| The show's device map: devices (key, name, kind, last address), which roles each held, term numbers | **With the event** (`setlist::Event`), falling back to the setlist when it has no event (decided by default; the owner hasn't objected). It is a document field, synced like other setlist data. |
| Rig specifics: DMX universes, node addresses, fixtures, patch, audio interface for the room | **The venue** (`VenueRef`). A show names roles and devices, never a venue's outputs. Lights reads its outputs from the venue on its own machine. |
| Each device's mode for a show | Locally on that device, per event **(guess)**. Not in the document, because the phone and the ops-mac want different modes. |
| Which rig profile was loaded on the Signal holder | With the show's device map, so a restart reloads it **(guess)**. Never loaded by default on any other device. |
| Live link state, health | Never saved |
| The loaded set | Restored on next start ("reopen last set?") **(guess)** |

---

## 9. Plan

Each step is small, lands alone, and has its own test.

1. **Show model, pure.** Add a crate `show` (path to settle with the layout
   tool), with `ShowRole`, `Show`, holders with terms, `ShowAction`
   (assign, take over, hand over, forget) and `Show::apply`, plus a
   `route(action_kind) → Here | There(key) | Nobody` rule.
   *Test:* unit tests, including two devices taking the same role with
   different terms.
2. **Loaded vs Browsing.** **(built:** browsing never replaces the loaded
   set; `launcher_model::loaded`, `tests/launcher.rs`
   `browsing_another_set_leaves_the_loaded_set_and_only_play_replaces_it`.
   The light open is still to do.**)** Stop `leave_setlist` from closing the loaded set.
   Split "open setlist" into a light open (document and light data) and the
   engine load.
   *Test:* in `apps/studio/src/tests/launcher.rs`, open a set, browse a project,
   come back, and the set is still loaded with the engine untouched.
3. **Mode switch.** **(value built:** `launcher_model::device_mode`, mapped
   from today's selector by `link_mode::device_mode`; no switch on screen,
   Control and Synced not running yet.**)** Add a `Mode` (Control · Synced · Follow · Full) that
   replaces `link_mode::Mode`. Control opens no audio device. Synced is
   `Hearing::Reference` plus the follower. Move the toolbar control to the
   Session page.
   *Test:* pure mapping tests, plus engine reference mode run offline.
4. **Load on demand.** **(Signal built:** controller until Load, Unload
   takes the rig off; `tests/layout.rs`
   `signal_live_is_a_controller_until_load_and_unload_takes_the_rig_off`.
   Ignition's outputs gated by the Lights role: still to do.**)** Signal starts as `Controller` on first open and never
   loads a rig until Load is pressed (changes `signal_live.rs`). Ignition's
   outputs are gated by the Lights role.
   *Test:* opening the Signal tab creates no rig track. A device without Lights
   sends no frames, checked with `dmx-out-fake`.
5. **Health in the carrier contract.** Add `health()` to `carrier`, and to
   `carrier-fake` and `socket-carrier`.
   *Test:* conformance extended with lost-peer and latency-reported cases.
6. **`iroh-carrier`** (built: section 11).
7. **Show links.** Keep one link per device in the map, route actions, and
   send the holders' state back.
   *Test:* three fake devices plus one controller. Each set's actions arrive at
   the right device.
8. **Devices view, chips, invite.** Build these as Dioxus pages, iterated
   under dx serve.
   *Test:* view-model tests and screenshots.
9. **Failover.** Add takeover with terms, reconnect, and the role-lost UI.
   *Test:* drop the Lights fake mid-song; the frame holds, the chip goes red,
   another device takes over, and the old one returns as standby.
10. **Clock across machines.** Run `Source::Studio` over the show link with
    `transport-sync`.
    *Test:* two engines offline with a fake link delay stay within N samples.
11. **Web listener.** A streamed set with no show link.

**Risks.**

- **Clock sync over Wi-Fi:** jitter can be tens of ms. Wire Tracks and Lights
  where possible, and show the error in the chip.
- **Two DMX senders:** terms plus standby-sends-nothing protect against this.
  Test it.
- **The engine is in-process today:** the hub holds `Arc<Engine>`, so routing
  means every page must act through an action, never a direct engine call.
  This is the largest refactor.
- **Phones:** iOS suspends networking in the background, so a phone
  controller must reconnect fast. **A phone may hold Lights and send DMX
  itself** (owner), typically as a backup: while it holds Lights it stays in
  the foreground, and the app warns that leaving it drops the lights.
- **Passes in invites:** a QR code on screen can be photographed. Pass-once
  plus expiry limits the damage.

---

## 10. Decisions

The owner's (2026-12-09):

1. **Remote Ableton and Detached are settings inside the other modes**
   (Follow and Full), not modes of their own.
2. **A dropped role is taken over only by a press**, never automatically.
3. **Full redundancy** (such as a hot standby for lights) is a later goal:
   planned, not in the first steps.
4. **A phone may hold Lights and send DMX itself**, typically as a backup.
   It stays in the foreground while it does, and is warned.

Decided by default (the doc's recommendation; the owner hasn't objected):

5. **Synced** plays the references in time with the show when there is one,
   on its own clock otherwise.
6. **The device map lives on the event**, falling back to the setlist.
7. **Invites last until revoked.**
8. **Gigs are LAN-only by default**, with a relay as an option.

Still open (smaller guesses in the text): how long before a link counts as
lost (2 s proposed), whether each device's mode is kept per event, and
whether the last loaded set is offered again at start.

---

## 11. The engine on another computer (built, Session)

One person, two of their computers: the song is open on the **home**, which
plays it, and the whole window is on the other. It is the same Session on both
(no lighter one): where the engine runs is a choice in the window, the **Engine**
chip at the right of the status bar.

- **Off until it's turned on**, per computer: Settings, Devices & Sharing, "Open
  this computer's projects from them". Before that there is no endpoint and
  nothing listens. The computers are paired once with a code shown there (ten
  minutes, once) and known by their keys from then on
  (`<data>/studio/machines.json`, `device.key`). **Forget** ends what one is doing
  at once.
- **What goes over the line** (iroh, one endpoint a device, straight when it can
  be and else through our relay), each a protocol of its own and let in by the
  rights kept for the key that calls (listen, edit, record):

| Protocol | What | Crates |
|---|---|---|
| `fts/session/sound/1` | the finished mix, lossless, each frame with home's clock and its place in the song | `sound-stream`, `sound-link` |
| `fts/session/media/1` | the open song's recordings, or their small copies, to a device that may edit it: known by what's in them (SHA-256), gone on with where the line broke, what the playhead needs first, and only from the song's own folder. Answered by a home; no screen asks for them yet (#1022) | `media-transfer`, `media-link` |
| `fts/session/document/1` | the session itself, as any window's | `iroh-carrier` |
| `fts/session/desk/1` | the transport's moves, a control while a hand holds it, what home's transport and meters are, its projects, waveforms, what an effect shows of itself | `home-machine`, `home-link` |
| `fts/session/pairing/1` | the code, once | `home-link` |

- **The window asks its own engine as ever**, and that answers with what's
  **heard** here: the playhead, the meters and a ride's place are those of the
  frame leaving this computer's speakers, not of the one home is making
  (`apps/studio/engine-assembly/src/elsewhere.rs`). Its own mix is let go of.
- **An effect's window shows the effect at home**: its spectrum, its gain
  reduction, its tail. They're asked for only while a window is open, all in one
  question, at most twenty times a second and with at most two of them on the
  way (`home_machine::effects`): on a slow line the second goes out halfway to
  the first one's answer, and an answer that was overtaken isn't drawn. An older
  home doesn't answer, and the window stands still as it did. A page in a
  browser asks the same way
  (`elsewhere_view::Song::effect_feeds`).
- **When the line drops** home goes on and keeps the song. The window says
  "Connection lost" and joins again by itself. A move of the transport made
  meanwhile is refused, never kept for later; an edit goes there once it's back.
  That's said of the line alone: when nothing at all has come over it for five
  seconds (`home_link::desk`). While sound doesn't come over a line
  that's up the window says "No sound" and "Waiting for sound…" (a phone's page
  the first alone, so nothing moves under a thumb), and every control works on:
  a busy home makes none for seconds.
- **A seat opens its screen.** Whoever the open set's lineup names sits down as
  they join (`SessionAction::Seat`, by the computer that has the song;
  `apps/studio/src/players.rs`), and a device that joined from elsewhere opens
  on what the seat needs, once (`seat_screens::opens_on`). A sub is given a seat
  in View > Players. It gives nobody any right. Such a device that hears no more
  of the session says "On your own" across its top and joins again by itself
  (`session_host::Host::is_on_its_own`).
- **Home started again** opened its song anew: every device goes on in that at
  once. What was done on one while home was away, or just before, may not be in
  it (`session_host::Host::is_lost`): it's kept beside, in "Not taken in", and
  its person is told where. A page in a browser says to make the last changes
  again. A page from before 26.12.4 stays on the old song by itself: home finds
  it (`Door::finds_one_behind`) and leads it to the song, with a word on what
  became of its changes (`Open::for_one_behind`). With no song open yet, home's
  door names no session to anyone: the song stays on the device as it was, says
  that it was closed there, and goes on once it's open again.
- **One side newer than the other.** A word that isn't known is passed over; the
  page says it's out of date and to load it again, an app says to update it.
- **A song takes nothing but changes to itself.** Home looks at what a copy says
  it holds and at what it sends before any of it goes on (`session_link::door`),
  and its history looks again (`SessionHistory`), whatever song it's said to be
  for and however old the device's Session is. A song is only begun by whoever
  does it in the copy it comes from, which says who they are: what others began
  is another song, however small. A copy that holds another song is
  told so: it's kept beside, in a project called "Not taken in", its person is
  told where, and the song is fetched again. A page in a browser has nowhere to
  keep one and says that its last changes are gone.
- **A song that has another mixed into it already** says so when it's opened, and
  nothing in it is changed. `cargo run -p session-history --example sort-out --
  <song> <new folder> [older.session]` puts it together again in a new folder,
  from its history and without the other song, and says how it compares.
- **Not from the other computer yet**, and said so when it's asked for:
  recording, exporting, importing, measuring a whole song, finding missing files.
- Home may be silent in its own room while it's heard elsewhere (Settings, on by
  default); what it sends on is the same.
- An agent does all of it with `studio.settings` and `machines`.
- What each listener's line is like goes to telemetry (`metric::REMOTE_*`):
  numbers and "direct" or "relay", no names, keys or addresses.

### Paired, or a synced folder

Two ways to have a song on two computers, and they aren't the same thing:

| | **Paired** (this section) | **A synced folder** (Drive, Syncthing, a shared disk) |
|---|---|---|
| Where the song is | on one computer, the home; the other opens it there | a copy on each |
| What goes over | every step, as it's made | the song's text, when it's saved |
| How soon | as soon as the line is quick: within a second, both ways | at the other's next save or opening |
| Who plays it | the home's engine, heard on both | each its own |
| Both at work at once | yes: one document, each their own undo | yes, but neither sees the other till they save; what the other changed comes in on top as one undo step (`session-history`'s `disk`) |
| With the line down | goes on, and is sent once it's back | goes on |

Keep `.session-history` out of what's synced: it's one computer's own record of
its steps, open for as long as the song is. Without it the song opens from its
text. Tests: `a_fader_and_an_item_are_at_the_other_within_a_second_both_ways`
(`apps/studio-web`), `two_computers_on_a_synced_folder_have_each_others_work_after_a_save`
(`session-history`). A chart open in Keyflow is a third thing: it's live, over a
document on Drive (`song-room`, `drive-carrier`). Session doesn't use that.

### While Session is closed (Linux)

"Reachable when Session is closed", in Settings, Devices & Sharing, is off until
a person turns it on. The sign-in offers it once, off. With it on, a program without a
window is started when the person logs in to the computer: the **doorkeeper**,
`session home` (`apps/studio/src/machines/doorkeeper.rs`). It has no engine, no
sound card and no song open. It answers the devices that may come in, says
which songs there are, and for whoever opens one, a copy of one, or makes a
**new song** (a name and a tempo, in this computer's songs folder), it starts a
Session without a window that has it.

- **One answers at a time.** The turn is a lock on `<data>/studio/answers.lock`
  (`machines/turn.rs`), gone with the process that has it, however that ends. A
  Session that starts asks the doorkeeper for it over a socket of its own; the
  doorkeeper closes its line, lets go and starts itself anew, waiting as a
  process of a few pages with no line open. When the Session ends, it is back,
  in under a second. The devices call again by themselves, on the same key.
- **The Session it started** says so once the song is open, and only then is the
  device told. If it ends before that, or can't have its turn within 15 seconds,
  the doorkeeper keeps the line, or has it back, and the device reads why.
- **It ends by itself** when nobody was at the song for ten minutes, thirty when
  the song was changed (`machines/rests.rs`): never while it plays, records or
  computes, nor before what was changed is on the disk. What was changed since the
  last save is kept as when a window is closed. Where the song was left is kept
  too, and it opens there again for a device (`machines/left.rs`).
- **At the desk**, Session's window opened on the song that's open for a device
  joins it, as a second window does. Opened on another, it's a Session of its
  own; the devices stay with the first until that ends.
- **Closing the window** leaves the doorkeeper. A device that was at the song
  comes back to it: the doorkeeper opens it again for them, where it was.
- **A new version** is used from the moment nobody is there: the doorkeeper starts
  itself anew as the build its command leads to, ten seconds after that was
  installed.
- **Turned off**, the unit is stopped and removed, and nothing listens.

It's a unit of the person's own systemd (`session-home.service`), so it starts
with the login, not when the computer is switched on. A Mac's is not made yet.
A Session built before the doorkeeper knows no turns: close it before the switch is
turned on.

### The same in a browser

Session's web app does it too, on a computer (Chrome tried) and on a phone
(WebKit tried, at a phone's size): Home lists **Computers**, one is paired with
the code it shows in Settings, Devices & Sharing, and its open song or another
of its projects opens as a set of one song (`another-computer` in the address:
nothing of the song's or the computer's is there). The pages are the web app's
own, `session-touch`'s on a phone, the arrangement and the mixer with the
transport over them on a wide screen.

- **The browser's key** is made in it and kept in its storage, never in the
  address, history, a log or telemetry; the code is typed, never in a link.
  Home lists it by what it is ("Safari on iPhone") and forgets it like any
  computer. Safari deletes a site's storage after seven days of use without a
  visit, unless the site is on the Home Screen: it's paired again then.
- **Always through the relay**: a browser has no other way. The line under the
  song says so, with the delay heard.
- **Sound** starts in the press that opens the song or plays it, at the song's
  own rate (nothing to change on the computer), in an AudioWorklet; no
  SharedArrayBuffer is needed. It plays with the silent switch on, keeps the
  screen on while it plays, and starts again by itself when the page is seen
  again or a press is made.
- **The page takes the song's session and the waveforms it shows**, never the
  recordings.
- A tab loaded again comes back to the song. A second tab takes the place of
  the first: one key is one listener.
- **Not in the browser yet**: the desktop's docks, menus and plug-in windows; a
  phone's arrangement is for looking at.

| Part | Where |
|---|---|
| The song's copy, the list, the line, waveforms asked for, as plain values | `features/session/remote/elsewhere-view` |
| The endpoint, the key, pairing and the calls | `apps/studio-web/web-assembly/src/elsewhere.rs` |
| Taking turns with the page | `apps/studio-web/src/elsewhere.rs`, `elsewhere/sitting.rs` |
| Decoding and playing | `web/engine/far-sound-module`, `web/engine/js/far-sound*.js` |

### On the iPhone

The Session app does it as the desktop's window does (it is the same program:
`apps/studio/src/machines.rs`), on the pages a phone has: Home lists
**Computers** as the web app's does (`elsewhere-view`'s own list), and a song
there is a set of one, on the Session tabs, with the line under its name.

- **At home the line is straight** (iOS asks once whether Session may use the
  local network; refused, it goes through the relay), so the delay is shorter
  than the browser's.
- **The screen locked**: it plays on, for the app plays sound in the background
  as it does for its own songs. Through a call, or another app's sound, the
  song plays on at home, where others may hear it, and is heard again where it
  is by then (`devices/sound_taken.rs`). A song of the phone's own waits for
  Play after five seconds.
- **The line down** is on every page: the mark beside the song's name, and a red
  band over the page, which is dimmed. A press then changes nothing here or
  there, and the band says so (`session-touch`'s `far.rs`). The first sign is
  the sound: 1.5 s without any counts as down, before the line itself is known
  to be, and it counts as down until the sound is back.
- **The phone plays one rate** (48 kHz). A song at another is converted to it,
  and the line says so ("44.1 → 48 kHz"): `sound-stream`'s `convert.rs`, a
  windowed sinc of 128 frames, flat to 20 kHz. So does a computer whose sound
  card is set to another rate. The browser needs none of it.

Designed, not built: a link that only listens;
recording from the other computer, which is the same as a second person
recording in a shared song (the sound's clock, the rights and a reserved
`fts/session/media/1` leave room for it).

## 12. Your own devices, by your account (built, Session)

Sign in to Session on two computers with the same FastTrackStudio account and
each lists the other by name, says whether it's open now, and opens its
projects as section 11 has it, with no code. The code stays, for a computer
without an account.

The account server is `https://auth.fasttrackstudio.app`. It's asked nothing
until somebody signs in. `STUDIO_ACCOUNT_SERVER` names another one (an `https`
address, or one on this computer for a trial); empty, it takes the sign-in away.
The iPhone app signs in on the system's sheet over the app, from the list of
computers on its Home; its own songs aren't opened from elsewhere.

A browser signs in from the same list, on `session.fasttrackstudio.app`: the
account server sends a login for Session back to no other page. A deploy
elsewhere names its server as `account` in `config.json` (empty: none); with
neither, a code is the way to a computer. The account server's page takes the
place of Session's and comes back to it. This sign-in is not the one Drive's
setlists are read with: that one stays as it is, and its token puts no device on
an account.

- **Signing in** is in Settings, Devices & Sharing, on the system's browser, and
  always asks for a fresh login. Beside the button is the switch that lets the
  account's other devices open this computer's projects, on unless it's turned
  off there, and one line that says what that means.
- **The account's mail address has to be confirmed**: until then it takes no
  devices. The window says so in the place of the sign-in, with a button that
  opens the account's profile page, where the code is sent and typed in, and one
  that then connects this computer with the login already made (good for ten
  minutes; after that the browser asks again).
- **A device on the account has the rights of a paired one**: it may listen and
  edit. Only the account's own; never an organisation's or anyone else's.
- **A device speaks by its own key**, the one its connections prove
  (`device.key`). The login's token puts that key on the account, once, and no
  token is ever written down. It's held in memory for at most an hour after, to
  read and change the person's organisations (`features/session/accounts/README.md`). Each question to the server is
  signed for that server, that call and that moment.
- **The server only introduces**: it keeps a name, a kind, the key, the relay and
  when the device was last seen. No project's name, no sound, no song. Whether a
  device is open now is asked of the device itself.
- **A new device shows a notice** on the others, with Remove.
- **A browser that's signed out forgets its key**, and with it every computer it
  knew, those paired by a code too. The key is kept until the server has been
  told, and the computers are gone from the list at once. The same happens in a
  browser that was removed.

How soon a device that was removed, or signed out, is let in no more:

| Where | When |
|---|---|
| At the computer it was removed on | at once, and what it was doing there ends |
| At one that's open and online | in a moment: it's told to ask the server. If that doesn't reach it, within a minute, which is how often each asks |
| At one that can't reach the server | seven days after the server's last answer, when all the account's devices are refused until it answers again |

A device this computer has never heard of is let in only once the server has
listed it, so never while the server can't be reached. A computer paired by a
code goes on as before when this one signs out; removing a device from the
account takes its code away too, since it may be the one that was lost.

Crates: `account-devices` (what's asked and answered, no network),
`home-machine`'s `Machines` (who may come in), `home-link`'s `hello` (whether a
device is there), and when it's asked and of whom: `studio-assembly`'s
`remote/account.rs`, and `studio-web-assembly`'s `elsewhere/account.rs` for a
page.
