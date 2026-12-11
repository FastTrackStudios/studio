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
`studio-web`, `device-relay`); `studio-mcp` gains no dependency (its
`devices` module is over `architect-surface` alone). No implementation
crate changes, so no recompile count goes up beyond the new crates' own
(`cargo xtask layout` checked in the PR).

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
→ {"id": 7, "ok": null}                                           or "refused" / "error"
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
(the open set's songs with their lights), `studio.open` (where the page is).
Anything else: `not_served`, with what it does serve.

## Finding and picking a device (the MCP side)

| tool (op) | does |
|---|---|
| `studio_devices` (`studio.devices`) | every device: this machine's control sockets (`local:<pid>`), then each relay's; name, platform, app, what's open, online, access, which one calls go to now |
| `studio_use_device {device}` (`studio.use_device`) | every later call goes to that device (by id, or a unique name/app/platform match: `"web"`, `"Chrome"`). `{device: null}`: back to the local app |

Both are in the `core` and `ignition` sets (they're added to whichever
sets a profile starts with), so an agent sees them at once.

Server flags (`ignition mcp`, `studio mcp`, and later `session mcp`,
`signal mcp`, all over `studio_mcp::server_as`):

```sh
ignition mcp --relay wss://devices.fasttrackstudio.app/devices      # token: the fts-auth session on this machine
ignition mcp --relay ws://100.64.0.7:4719 --relay-token-file ~/.config/fts/relay-token
FTS_DEVICE_RELAYS=wss://…  ignition mcp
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
- *Designed*: the app starts the link itself when Settings → Devices →
  "Let agents reach this app" is on (the same `link`, in-process); until
  then the command is the opt-in.

### Web (a browser tab)

- The page dials the relay named by its `config.json` (`"devices":
  "wss://…"`, deployed beside `drive`), or `?device=<url>` in development,
  **only when the tab's consent says so** (`localStorage` `fts.device.access`:
  `off` by default, `read`, `control`; Settings shows the toggle, *designed*
  UI, the setting is read today).
- Signed in, it sends the Drive/fts-auth access token it already holds
  (`web-drive-access::sign_in::fresh_token`); the made-up library (no
  Drive) sends `fts.device.token` from `localStorage` (tests, local relay).
- Its id is per tab (`sessionStorage`), its name says the browser and app;
  two tabs are two devices.
- **Lifecycle**: the link lives while the tab does. A hidden tab keeps its
  socket (Chrome throttles timers, not WebSocket messages); a frozen or
  discarded tab drops off and shows offline; `pagehide` closes it cleanly;
  the page reconnects with backoff (1 s → 30 s) and on `visibilitychange`.
  A token about to run out is refreshed and the link re-registers.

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
  subject** (the relay asks the issuer's `/oauth2/userinfo`, caches the
  answer for 60 s, and re-checks a long-lived connection every 5 min; a
  revoked token closes it). Another user sees no device and can't address
  one (an unknown id and someone else's id answer the same `not found`).
- **Per-device consent**, off by default: `off` (never links), `read`
  (reads only: ops whose effect is `reads`), `control` (everything but
  destructive ops, which still need the app's own confirmation). The
  **device enforces it** (it knows each op's effect); the relay enforces it
  too from the effect the request names, so a buggy agent can't get past
  either.
- **Audit**: the relay appends one JSON line per request to its audit log
  (when, user, agent name, device, op, effect, outcome, milliseconds; no
  arguments or answers, which can carry content), and each device keeps
  the last 100 in memory (*designed*: shown in Settings → Devices, with
  "an agent is connected" in the status bar while one is).
- **Nothing public without auth**: the relay refuses a connection whose
  first frame isn't a valid bearer within 5 s, checks `Origin` for browser
  connections against an allow list (`*.fasttrackstudio.app`, localhost in
  development), limits frames (1 MiB) and requests per connection, and
  serves nothing else (no listing without a token, no HTTP pages).
- Tokens never on a command line or in a URL: `--relay-token-file`
  (`0600`, refused otherwise), the fts-auth session file, or the page's
  own storage.

## Latency (transport and lighting)

Measured by the phase 1 test on one machine (loopback relay): an op's
round trip agent → relay → web tab → back is reported in the test's
output (see PR). Across the internet the relay adds one round trip to
wherever it runs:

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

- `device-link`: the wire types, `Access`, the relay (tokio, tungstenite),
  the native device link, `RemoteSurface` and `RelayClient`; tests: two
  users can't see each other's devices, a read-only device refuses a play,
  an offline device answers `unavailable`, ops round-trip, a group is one
  step.
- `studio-mcp` `devices`: `Directory`, `Targeted`, `studio.devices`,
  `studio.use_device`; tests with a fake directory: listed, chosen by id
  and name, back to local, a device without the op says so.
- `ignition mcp --relay` / `studio mcp --relay`, `ignition link`, and the
  directory over local cards and relays.
- `apps/device-relay`.
- The web device in `studio-web`; `tests/web/device-check.mjs` (`just
  devices-check`): the relay started locally, ignition-web in headless
  Chromium on the made-up library registered through it, `ignition mcp
  --relay` listing it, `studio_use_device`, `lighting_setlist`,
  `transport_play`, `read_get_transport`, `transport_stop`, and a
  read-only tab refusing the play.

## Phase 2

1. Settings → Devices in each app (the consent toggle, the audit list, "an
   agent is connected"); the desktop app starting its link from the setting.
2. iOS: the link in the foreground, asleep/awake states, the APNs "open me"
   notification.
3. The relay's issuer check against fts-auth in production (built behind
   `--issuer`; proved against a fake issuer only), its Nix package and the
   VPS deploy above.
4. More of the web device: chart/lyrics reads, `look` (a picture of the
   page via an offscreen canvas), Ignition's lighting ops once the web
   engine runs the show (today the stage page's).
5. Move the link onto architect's devices (iroh, the account pass,
   `Principal::Host`) when Studio's apps adopt the architect node; the
   requests stay.
6. `session mcp` and `signal mcp` get the same `--relay` (they use
   `server_as`, so the tools come free; only their flags).
