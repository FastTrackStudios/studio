# Band member following the chart

**Who.** A player in the band (bass, keys, a singer) at rehearsal or on a
Sunday, while the leader runs Session with the tracks. They downloaded
Keyflow only to see the chart. They have a phone or an iPad, no account,
and a minute before the count-in.

**Done.** Their part's chart is on screen, in their key, **following
Session's playback** (the current bar marked, the next section coming up,
the page turning itself) **within two taps** of opening Keyflow, in **under
30 seconds**.

**App.** Keyflow (see [Rehearsal charts](rehearsal-charts.md) for what the
app is). Keyflow has no audio engine: it follows Session's transport, the
shared session's state (`docs/apps.md`, "One shared session").

## Today (2026-12-15)

**Since this was written** (2026-12-22): `apps/keyflow` is built, for the
desktop, a phone and the web. It opens charts, edits them together with a
Session on the same computer and plays them itself, but it doesn't follow
Session's playback, so this journey still can't be walked.

As it was then: not walkable. There was no Keyflow app, and
keyflow.fasttrackstudio.app's
editor had no way to follow anything. What exists for following Session
is Ignition's and Signal's: `--follow-session <host>[:port]` with the
session's pass (`--session-pass`, `STUDIO_SHOW_PASS`), over the show link
on port 47711 (`show-link`, `show-follow`): a host name and a pass typed
on a command line. Session's own Chart tab already follows its playhead
with the song's progress bar ([j2-02](shots/j2-02-chart-tab.jpg)), but
only inside Session.

**Then: blocked at step 1** (no app). Done never reached.

## The shortest path (designed)

| # | screen | they do |
|---|---|---|
| 0 | Keyflow opens. Session is found running on the same network (it advertises itself, `_fts._udp` on the LAN), so the main UI's top shows one banner: "**Thursday rehearsal** is playing on *Sam's MacBook* · **Follow**" | press **Follow** |
| 1 | "Which part?" the set's parts as large buttons (Keys · Bass · Drums · Electric · Acoustic · Vocals · Master rhythm), the choice remembered for this set | press **Bass** — the chart opens on the song Session has loaded, in the part's key, the current bar marked — **done** |

Two taps. Then, each in place and optional:

- **Transpose:** − / + by the chart's title, for this device (a capo, a
  different singer); shown as "Ab (capo 1 → G shapes)".
- **Annotations:** draw or type on the chart, kept as theirs on the device;
  on sign-in, kept with the song in their account.
- **Following:** the chart turns pages on its own; a scroll by hand pauses
  following until "**Back to the playhead**" is pressed or the next song
  starts.

**Other ways in, each one step to the same two taps:**

- **Not on the same network** (a venue's guest Wi-Fi, a phone on data):
  the leader's Session shows a **join code and QR** in its share menu
  ("Band can follow: 4-digit code"); Keyflow's banner becomes "**Join a
  session** · code", one step more.
- **From a part link** the leader sent before rehearsal: the link opens
  Keyflow on that part already; when that set starts playing in Session,
  "Playing now · **Follow**" appears on the part. One tap.
- **The app's not installed:** the QR opens keyflow.fasttrackstudio.app
  with the code filled in; the store's link is offered after the song,
  never before.

Joining never needs an account: the session's join code (or the LAN's
pass, held by Session and handed over by the Follow press on the same
network) is the permission, and the leader's Session lists who follows and
can drop anyone.

## Automatic

- **Finding Session:** LAN discovery on open and while the main UI shows;
  the banner only when exactly one session plays (a list when several).
- **Part and key:** the last part chosen for this set; the part's key from
  the set; their transpose on top.
- **Page turns:** the chart scrolls one system ahead of the playhead; a
  section jump in Session jumps the chart.
- **Losing the link:** the chart keeps its place on its own clock
  (`transport-sync`'s estimate) and says "Reconnecting…" quietly; it
  re-locks when the link returns.

## Empty states and hints

| where | empty | the button |
|---|---|---|
| no session found | "Nothing playing nearby. Ask the leader for the session's code." | **Enter code** · **Scan QR** |
| Session playing a song with no chart for this part | "No Bass chart for *Harbor Lights*. Showing the master rhythm chart." | — |
| the join code is wrong or expired | "That code isn't playing anything now. Check it with the leader." | **Try again** |

Hint, once: the first time following pauses because they scrolled, "Tap
**Back to the playhead** to follow again".

## Integration test

`apps/keyflow/tests/integration.rs`, `onboarding::band_member_follows_the_chart`,
`#[ignore = "integration: Session playing headless and Keyflow headless on fresh data folders, joined over a deterministic link"]`.
It is built with `apps/keyflow` and ignored; every step in it is still a
`todo` naming the gap in its way.

- **Arrange:** one `Executor` and its `ManualClock` for both apps; Session
  headless on the made-up library (`library_bundle::give_made_up`) with its
  set loaded, its sound card a fake; Keyflow headless at a phone's size on
  a fresh data folder; the two joined by a `deterministic::Link` each way
  (20–60 ms delay, 5 % loss from the seed) standing in for the LAN carrier,
  and Session's discovery answered over it.
- **Act:** Session presses Play on song 1; Keyflow opens, sees the banner,
  presses Follow, presses Bass. The clock advances through song 1's first
  two sections; Session jumps to the chorus; the link drops for 2 s.
- **Assert:** after the two taps the chart shows song 1's bass part; the
  marked bar matches Session's position to within one bar at every second
  of the clock; the chart jumps to the chorus within 200 ms of Session's
  jump; through the 2 s outage it keeps moving and re-locks after.
- **Record:** steps (budget 2), time to done (budget 30 s).

## Gaps, ranked (each a small PR)

| # | gap | owner |
|---|---|---|
| 1 | ~~`apps/keyflow` exists and opens on its main UI~~ built (shared with rehearsal charts #1) | Keyflow thread |
| 2 | Keyflow follows the shared session's transport: the `follower` crate's source and chase, no audio | Keyflow thread |
| 3 | Session advertises its running session on the LAN and accepts a follower by a Follow press (the pass handed over, not typed) | Session thread |
| 4 | the part picker on Follow, remembered per set; the part's key and the device's transpose | Keyflow thread |
| 5 | the chart's playhead: current bar marked, page turns, pause on manual scroll, "Back to the playhead" | Keyflow thread |
| 6 | join by code or QR for followers off the LAN (through the VPS relay) | Session thread + Drive thread |
| 7 | Session lists followers and can drop one | Session thread |
| 8 | a part link that turns into Follow when its set starts playing | Keyflow thread |
| 9 | annotations on a chart, the device's then the account's | Keyflow thread |
| 10 | two apps on one `ManualClock` in one test, joined by `deterministic::Link` (a carrier over `Link`) | Session thread (`apps/studio` harness) |

**Top 5:** 2, 3, 4, 5, 6.
