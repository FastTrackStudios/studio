# MCP across devices: an agent driving the apps you have open

Owner's goal (2026-12-11): the apps' MCP servers (`ignition mcp`, and
`session mcp` / `signal mcp` as they land) **target different devices**. An
iPhone can't run an MCP server, but the server on the architect VPS or on a
desktop must see and drive the user's running apps wherever they are: iOS
Session/Signal/Ignition, another desktop's apps, and the web apps open in a
browser (`session.`, `signal.`, `ignition.fasttrackstudio.app`).

This page is the design and the state of it. **Phase 1 is built**
(see [What phase 1 built](#what-phase-1-built)); the rest is marked *designed*.

## In one paragraph

Every running app instance can become a **device**: it dials a **relay**
over a WebSocket (outbound only, so a phone, a tab or a NAT'd desktop is
reachable), signs in as the owner's fts-auth user, says who it is (name,
platform, app, what's open) and what it allows (**read** or **control**),
and then answers the **same requests its local control socket answers**
(`agent-socket`'s newline JSON: `run`, `windows`, `look`) plus whole MCP
ops (`op`, `ops`, `group`). The MCP server lists devices from its own
machine's control sockets and from the relays it's given, picks one with
`studio_use_device` (as `studio_use_song` picks a song), and from then on
every tool runs there. No device chosen: the local app, as today.

```
 agent ──MCP──► ignition mcp  (desktop or VPS)
                 │ studio_devices / studio_use_device
                 ├── local: agent-socket (Unix socket + card)  ─► Ignition on this machine
                 └── relay: wss://…/devices (fts-auth bearer)
                          ├─► web Ignition in a browser tab  (the page dialled out)
                          ├─► `ignition link` beside a desktop Ignition on another machine
                          └─► iOS Ignition while in the foreground   (designed)
```

## The pieces

| piece | crate (kind) | what it does |
|---|---|---|
| the wire | `features/control/agents/device-link` (library) | `Device` (id, name, platform, app, open, access, online), the relay frames, `Access` and what each allows; wasm-clean core (serde only) |
| the relay | `device-link` `relay` (native) + `apps/device-relay` (app) | routes an agent's requests to a device of the **same user**, refuses everyone else, keeps the last-seen list and an audit log |
| a desktop as a device | `device-link` `link` (native) + `studio link` / `ignition link` (`apps/studio/src/agent.rs`) | attaches to the running app's control socket (as `ignition mcp` does) and registers it with a relay; answers `op` with **that machine's** surface (its lens, its files) |
| a web app as a device | `apps/studio-web/src/device.rs` | the page dials the relay itself (`web_sys::WebSocket`), answers the ops it can serve from what the page holds (the set, the player) |
| the MCP side | `studio-mcp` `devices` module | `Directory` (lists and opens devices), `Targeted` (the surface the server runs on: the chosen device's, or the local app), ops `studio.devices` and `studio.use_device` |
| the directory | `apps/studio/src/agent.rs` `Devices` | local control-socket cards + each relay's devices; `device_link::RemoteSurface` for a relay's |

Layout: `device-link` is a library used only by apps (`studio`,
`studio-web`, `device-relay`; `ignition`'s tests); `studio-mcp` gains no
dependency (its `devices` module is over `architect-surface` alone). No
implementation crate changes. `cargo xtask layout` against the base
(`apps/integration`, 501 problems there): 503, the two new being
`device-link` (recompiles 8) and `device-relay` (0) not yet in
`layout-budget.txt`, for the integrator to record; the one count that
moved is `telemetry`, 28 → 29 (a new app calls its setup). Nothing else
got worse.

### Why a small relay, not architect's devices yet

The architect skill says reuse before inventing transport. What exists:

- **agent-socket**: the app's control protocol (newline JSON, a pass
  card). Reused unchanged as the request format; the relay only carries it.
- **architect's node / devices / iroh** (`architect-devices` admission, the
  account pass, iroh endpoints): the right long-term home ("every node is a
  peer"), but Studio's apps don't run architect's node or vox lanes yet:
  the web apps reach Drive over HTTP, the desktop serves agent-socket. A
  device link on iroh means adopting the node first. Phase 2 moves the link
  onto architect's devices (the relay becomes a node route, the bearer an
  account pass) without changing the requests.
- **Ignition's phone link** (`lan-carrier`, localhost + pass file) and
  **Studio Link / studio-connect-ableton**: LAN carriers for show data and
  Live's transport. They're one-to-one and pass-file based (no user
  identity), not a directory of devices; the device link doesn't replace
  them.
- **fts-auth + Drive** (`/studio/api` on the VPS, the `drive` client): the
  identity every app already has. The relay accepts exactly that bearer.

So the new code is only what nothing has: a rendezvous that a phone or a
tab can dial out to, keyed by the fts-auth user.

## The protocol

WebSocket, JSON text frames. Tokens go in the **first frame**, never the
URL (no access log carries them).

A device:

```json
→ {"device": {"token": "…", "id": "web-3f2a…", "name": "Chrome on a Mac",
              "platform": "web", "app": "Ignition", "version": "26.12.4",
              "access": "control", "open": {"setlist": "Recital", "song": "Fire"}}}
← {"registered": {"id": "web-3f2a…", "user": "<subject>"}}      or {"refused": "…"}
← {"id": 7, "op": {"name": "transport.play", "args": {}}}        (from an agent, id the relay's)
→ {"id": 7, "ok": null}                                           or {"id": 7, "fault": {"class", "message", …}}
→ {"open": {"setlist": "Recital", "song": "Fire", "playing": true}}   (whenever it changes)
```

An agent (the MCP server):

```json
→ {"agent": {"token": "…", "name": "ignition mcp on vps"}}
← {"welcome": {"user": "<subject>"}}
→ {"id": 1, "devices": {}}
← {"id": 1, "ok": [{"id", "name", "platform", "app", "open", "access", "online", "seen"}]}
→ {"id": 2, "to": "web-3f2a…", "request": {"op": {"name": "lighting.setlist", "args": {}}}}
← {"id": 2, "ok": {…}}
```

Requests a device answers: everything the local socket does (`run` an
action by name, `windows`, `look`), and:

| request | answer |
|---|---|
| `{"ops": {}}` | the ops it serves (name, effect, description, input schema) |
| `{"op": {"name", "args"}}` | the op's answer, or a fault (`class`, `message`, `detail`, `see`) |
| `{"group": {"begin": "<label>"}}` / `{"group": {"end": "<label>", "keep": true}}` | one undo step around a `batch` |

**A desktop answers `op` with its own surface**: `lighting.setlist` reads
that machine's session files, the lens reads that machine's project. That's
why the link answers whole ops rather than the agent composing the lens
over remote actions.

**A web app answers what the page holds**: today `ops`, `read.get_transport`,
`transport.play`, `transport.stop`, `transport.seek`, `lighting.setlist`
(the open set's songs with their lights), `read.get_followed_song`.
Anything else: `not_served`, with what it does serve.

## Finding and picking a device (the MCP side)

| tool (op) | does |
|---|---|
| `studio_devices` (`studio.devices`) | every device: this machine's control sockets (`local:<pid>`), then each relay's; name, platform, app, what's open, online, access, which one calls go to now |
| `studio_use_device {device}` (`studio.use_device`) | every later call goes to that device (by id, or a unique name/app/platform match: `"web"`, `"Chrome"`). `{device: null}`: back to the local app |

Both are added to the sets a profile starts with (`core`; `ignition` and
`lighting`), so an agent sees them at once; with `--tools` naming other
sets, `run` still reaches them. Every server made over `studio_mcp::Targeted`
offers them, even with no relay: this machine's apps are devices too.

Server flags (`ignition mcp`, `studio mcp`, and later `session mcp`,
`signal mcp`, all over `studio_mcp::server_as`):

```sh
ignition mcp --relay wss://devices.fasttrackstudio.app/devices --relay-token-file ~/.config/fts/relay-token
ignition mcp --relay ws://100.64.0.7:4719 --relay-token-file ~/.config/fts/relay-token
FTS_DEVICE_RELAYS=wss://… FTS_DEVICE_TOKEN_FILE=~/.config/fts/relay-token  ignition mcp
```

With a relay and **no local app**, the server still starts (the VPS case):
its tools come from the action table it was built with; a call before
`studio_use_device` says to pick one.

Fallback order: the device chosen → the local app the server attached to →
a refusal naming `studio_devices`. A device that goes offline mid-session:
calls refuse with `class: unavailable`, `retry: later`, and
`studio_devices` shows it offline with when it was last seen; the choice is
kept, so it works again when the device comes back.

## Each kind of device

### Desktop (this machine, or the tailnet)

- **This machine**: nothing new. Every app serving a control socket is a
  device (`local:<pid>`), found by its card as today.
- **Another desktop**: `ignition link --relay <url>` on that machine
  (beside the running Ignition, or `--library <folder>` for a headless one
  of its own, as `ignition mcp --library` does) registers it. The relay can
  be the VPS's, or one on the tailnet: `device-relay --listen
  100.x.y.z:4719` on any desktop (every node can be the rendezvous; no
  code path only the VPS has).
- `--access read` is the default; `--access control` lets an agent change
  things (never what destroys). SIGTERM or Ctrl-C ends the link and a
  headless app it started.
- *Designed*: the app starts the link itself when Settings → Devices →
  "Let agents reach this app" is on (the same `link`, in-process); until
  then the command is the opt-in.

### Web (a browser tab)

- The page dials the relay named by its `config.json` (`"devices":
  "wss://…"`, deployed beside `drive`), or `?device=<url>` in development (only the deploy's relay is sent the page's sign-in),
  **only when the tab's consent says so** (`localStorage` `fts.device.access`:
  `off` by default, `read`, `control`). Built: the setting is read. *Designed*:
  the toggle in Settings that writes it.
- Signed in, it sends the Drive/fts-auth access token it already holds
  (`web-drive-access::sign_in::fresh_token`); the made-up library (no
  Drive) sends `fts.device.token` from `localStorage` (tests, local relay):
  only to a relay on this computer or the one `fts.device.relay` names.
- Its id is per tab (`sessionStorage`), its name says the browser and app;
  two tabs are two devices.
- **Lifecycle**: the link lives while the tab does. A hidden tab keeps its
  socket (Chrome throttles timers, not WebSocket messages); a closed,
  frozen or discarded tab drops off and is listed offline (proved: a
  closed tab). Built: dialling again with backoff (1 s doubling to 30 s)
  when the socket closes; what's open sent when it changes (checked every
  second). *Designed*: dialling at once on `visibilitychange`, and
  re-registering with a fresh token before the old one runs out (today the
  token is read once, when the link starts).

### iOS (designed)

- **Foreground**: the app runs the same native `link` (Rust, tungstenite
  over TLS) as a desktop does, started when the app comes to the front and
  the consent setting is on.
- **Background**: iOS suspends a backgrounded app's sockets within seconds.
  The relay marks the device **asleep** with its last `open` state; calls
  answer `unavailable: asleep (iOS backgrounds the app): open it`. Two
  exceptions keep it awake: Ignition playing references on its own clock
  holds an audio background mode, and so keeps its link while it plays.
- **Waking**: *designed*, a user-visible APNs notification ("An agent
  wants to reach Ignition: open it") from the relay when an agent calls an
  asleep device, never a silent push that acts on its own (Apple doesn't
  allow reliable silent wakes, and an agent acting on a phone in a pocket
  should need a tap).

## Security

- **Owner's devices only.** Every frame after the first is routed only
  between connections whose bearer resolves to the **same fts-auth
  subject** (the relay asks the issuer's `/oauth2/userinfo` when a
  connection opens and caches the answer for 60 s; `--tokens` instead for
  a tailnet relay or a test). *Designed*: re-checking a long-lived
  connection every 5 min, so a revoked token closes it. Another user sees no device and can't address
  one (an unknown id and someone else's id answer the same `not found`).
- **Per-device consent**, off by default: `off` (never links), `read`
  (reads only: ops whose effect is `reads`), `control` (everything but
  destructive ops, which still need the app's own confirmation). The
  **device enforces it** (it knows each op's effect); the relay enforces it
  too from the effect the request names, so a buggy agent can't get past
  either.
- **Audit**: the relay appends one JSON line per request to its audit log
  (when, user, agent name, device, op, effect, outcome, milliseconds; no
  arguments or answers, which can carry content). *Designed*: each device
  keeping its last 100 and showing them in Settings → Devices, with "an
  agent is connected" in the status bar while one is.
- **Nothing public without auth**: the relay refuses a connection whose
  first frame isn't a valid bearer within 5 s, checks `Origin` for browser
  connections against `--origins` (exact origins; a connection with no
  `Origin`, not a browser, is let in), limits frames to 1 MiB, and serves
  nothing else (no listing without a token, no HTTP pages). *Designed*: a
  limit on requests per connection.
- Tokens never on a command line or in a URL: `--relay-token-file`
  (`0600`, refused otherwise) or the page's own storage. *Designed*: the
  desktop's own fts-auth session (`account-auth`'s store) as the token, so
  no file is needed.

## Latency (transport and lighting)

Measured by `tests/web/device-check.mjs` on one machine (loopback relay):
`read_get_transport` from the MCP client through `ignition mcp`, the relay
and a headless Chrome tab and back, **median 0.3 ms, worst 0.5 ms** over
20 calls. That's the relay's and the page's own cost; across a network the
relay adds the round trips to wherever it runs:

| route | expect | use it for |
|---|---|---|
| local socket | < 1 ms | anything |
| tailnet relay (a desktop at the venue) | 2–20 ms | live transport and lighting control |
| VPS relay | 30–150 ms + the device's link | programming, reads, setting up; not cueing on the beat |

The agent isn't the show's clock: cues land on the beat because each app
plays its show against the shared timeline (docs/apps.md), not because a
command arrives on time. An agent pressing play over a VPS relay starts
the set ~100 ms late; the apps following the transport still agree.

## Offline

- No relay reachable: the MCP server lists local devices only and says
  which relay it couldn't reach; the local app works as today.
- A device that loses the relay keeps working (its edits are local first);
  it reconnects with backoff and re-sends `open`.
- The relay keeps devices it has seen for 24 h as `online: false` with
  `seen`, so an agent knows the phone exists and why it can't reach it.

## Deploy (not done: for the owner)

The relay is one small binary, `device-relay` (`apps/device-relay`):

1. Build: `cargo build --release -p device-relay` (or the Nix package,
   *designed*: `nix build .#device-relay`).
2. Run on the VPS behind the existing TLS proxy:
   `device-relay --listen 127.0.0.1:4719 --issuer https://auth.fasttrackstudio.app --origins https://ignition.fasttrackstudio.app,https://session.fasttrackstudio.app,https://signal.fasttrackstudio.app --audit /var/lib/device-relay/audit.jsonl`
   as a systemd service (`DynamicUser=yes`, `StateDirectory=device-relay`).
3. Proxy `wss://devices.fasttrackstudio.app/devices` (or `/devices` on each
   app's origin) to it with WebSocket upgrade; keep `Authorization` and
   bodies out of the access log (the token is in the first frame anyway).
4. Each web app's `config.json` gains `"devices": "wss://devices.fasttrackstudio.app/devices"`.
5. Agents: `claude mcp add ignition -- ignition mcp --relay wss://devices.fasttrackstudio.app/devices`.

Nothing in phase 1 was deployed.

## What phase 1 built

| piece | where | proved by |
|---|---|---|
| the wire, the relay, the native link, `RelayClient`, `RemoteSurface` | `features/control/agents/device-link` | `cargo test -p device-link --features relay`: an op and a group round-trip; another user sees no device and can't reach one by id; a bad token is refused; a read-only device answers reads and refuses a change (also when the agent claims the change reads); destroying is refused; an offline device is listed offline and says so; a device whose access is off never links |
| `studio.devices`, `studio.use_device`, `Targeted`, `Directory` | `studio-mcp` `devices` (lib.rs: `pub mod devices` and one call in `server_as`) | `cargo test -p studio-mcp`: listed, chosen by id and by a word, ambiguity refused, back to local, no local app says to choose, a device's own refusal passes through, Ignition's session starts with the two tools, a server without `Targeted` offers none; the 11 tests before unchanged |
| `--relay`, `--relay-token-file`, the directory (this machine's cards + relays), `ignition link` | `apps/studio/src/agent_devices.rs`, small hooks in `agent.rs` and `launch/mod.rs` | `cargo test -p ignition --test integration devices::` (2.7 s): a headless Ignition linked through a relay; `ignition mcp --relay` with no Ignition on its own machine lists it, picks it, reads `lighting_setlist` from the linked machine's library, `studio_use_song`, `lighting_shows`, `read_get_transport`; the link stopped (SIGTERM): listed offline, calls say so, its headless app gone |
| the relay binary | `apps/device-relay` | the web check below runs it |
| the web device | `apps/studio-web/src/device.rs`, hooked in `app.rs` | `cargo test -p studio-web device` (answers, lights, read-only); `just devices-check` (`tests/web/device-check.mjs`): Ignition's web build (`apps/ignition`) in headless Chrome on the made-up library, two tabs (control, read), `ignition mcp --relay` with no local app: 13/13 (both tabs listed with what they show, a call before choosing says to choose, `lighting_setlist`, `transport_play`, the playhead moving, `transport_stop`, an op a tab doesn't serve says so, the read-only tab refuses a play, a closed tab goes offline, one audit line a request) |

Not done in phase 1: nothing deployed; iOS; the Settings toggle (the
setting is read from storage); fts-auth's issuer proved only by its code
path (`--issuer`), not against the real server.

## Phase 2

1. Settings → Devices in each app (the consent toggle, the audit list, "an
   agent is connected"); the desktop app starting its link from the setting
   (in-process, no command), with its own fts-auth session as the token.
2. iOS: the link in the foreground, asleep/awake states, the APNs "open me"
   notification.
3. The relay in production: `--issuer` against the real fts-auth (built,
   not yet run against it), re-checking long-lived connections every 5 min,
   a limit on requests per connection, its Nix package and the VPS deploy
   above.
4. The web link: dial again at once on `visibilitychange`, re-register
   with a fresh token before the old one runs out; more ops (chart and
   lyrics reads, `look` as a picture of the page, Ignition's lighting ops
   once the web engine runs the show, today the stage page's).
5. Move the link onto architect's devices (iroh, the account pass,
   `Principal::Host`) when Studio's apps adopt the architect node; the
   requests stay.
6. `session mcp` and `signal mcp` get the same `--relay` (they use
   `server_as` and `agent.rs`, so it's their flags only).

## The iPad on the venue's network (built 2026-12-12, not shipped)

The owner's path for an iPad with no internet: the stage computer (Voyager)
runs Signal beside Ignition and is the rendezvous; the iPad's Signal links
to it; an agent reaches the iPad through `signal mcp` on the stage computer.

```
 agent ──ssh──► signal mcp --relay ws://127.0.0.1:4719 --relay-token-file <pass file>   (stage computer)
                 │ studio_devices / studio_use_device ipad / signal_live.*
                 └── the hub: Signal --hub (device_link::relay::hub, 0.0.0.0:4719, the show's pass)
                          └─► the iPad's Signal: --agents control (or launch.json `agents`)
                              device_link::link::spawn, answered on the window's tick
```

| piece | where |
|---|---|
| the hub: a relay for one owner on a LAN, its token the show's pass | `device_link::relay::hub` |
| an app linking itself (a thread of its own, stopped when dropped) | `device_link::link::spawn` / `Linked` |
| a surface answered on the app's own thread | `device_link::queued` (`Queued`, `Inbox`) |
| Signal's window as a device: `signal_live.*` only, the owner's access checked against each action's catalog effect | `signal_assembly::device` |
| `--agents off\|read\|control`, `--relay <host>`, `--device-name`, `--hub`; on the iPad the same from `launch.json` (`follow`, `session_pass`, `agents`, `relay`, `device_name`, `hub`) | `apps/signal/src/app.rs` |
| an op only the chosen device serves reaches it; a device's own ops are listed | `studio_mcp::devices::Targeted::call`, `agent_devices::served_op` |

Proved by `apps/signal/tests/integration/ipad.rs` (loopback only, also run under
`unshare -rn` with no route out): the agent lists "Signal on the iPad"
(online, control), picks it, writes a cue and steps a section there; the
iPad plays it (≈0.3 s for the whole conversation).

**Not done**: an in-app screen on the iPad to set the computer, the pass
and the access (today `launch.json` in Signal's home); applying a change
without a restart; the device's `open` (it says only `{"app": "Signal"}`);
a TestFlight build. The iPad is off tonight's path (the owner plays FM9).

### iroh: one connection for follow and agents (designed)

Tonight's path is two TCP links to the stage computer (show-link on 47711,
the hub on 4719) and a pass typed once. The owner's design is one iroh
connection carrying both:

1. **One endpoint per app.** Each app runs an `iroh::Endpoint` with local
   discovery (mDNS on the LAN, no internet); the relay/VPS path is a
   fallback only. The stage computer's id is shown as a QR/code to pair.
2. **Pairing is the grant.** The iPad's owner allows the stage computer
   once (the access: read or control), stored on the iPad; it can be taken
   back there. Nothing is open by default. Later: fts-auth device access
   (architect's devices, `Principal::Host`) instead of a pass.
3. **Two ALPNs on the one connection.** `fts/show/1` carries the show
   link's frames (the `carrier` trait is the seam: an iroh carrier beside
   `lan_carrier`, so `show-link`/`follower` don't change), and
   `fts/device/1` carries the device frames above (the requests don't
   change: `ops`, `op`, `group`, `run`).
4. **Where the code goes.** An `iroh-carrier` impl in
   `features/session/transport-link/`, and the device link's transport
   behind a small trait in `device-link`, so apps only pick a transport.
5. **iOS.** Local network permission (already declared) covers it; mDNS
   browsing from Rust needs the multicast entitlement, so discovery on iOS
   goes through `NWBrowser` (Bonjour, `NSBonjourServices`) or a typed
   address until that's granted.
