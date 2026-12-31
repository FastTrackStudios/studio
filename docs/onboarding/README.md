# First run: onboarding for the four apps

The owner, 2026-12-15: "We need a full onboarding process that we can have an
integration test, where someone gets their very first open of the app and it
walks them through, or it's simple enough that it's really obvious how to do
what that person is trying to accomplish."

This folder is that design. It names five people, the moment each one is
done, the shortest path there, what we do for them automatically, and one
opt-in integration test per person that drives the real app from a clean
first launch to that moment and records the steps and the time. Each
person's page also says what happens today, walked from a clean first
launch, and ranks what must be built.

| who | app | done when | today | designed |
|---|---|---|---|---|
| [Live tracks for church](live-tracks.md) | Session (+ fasttrackstudio.app) | their own first song plays with tracks and click, under 5 minutes; Sunday's set saved to their account under 15 | **blocked** at step 3 (sign-in wall), 9 with a new account (no org); 4 steps on the demo, if you know `/demo` exists | 4 steps to the first song; 9 to the saved set |
| [Rehearsal charts](rehearsal-charts.md) | Keyflow | every part the band needs has a link that opens that part of the set, under 10 minutes for 5 songs | **blocked** at step 3 when walked, 2026-12-15 (Keyflow's site edited one chart). Keyflow is an app since then, with a list of charts and transpose; still no sets, parts or part links | 7 steps for the sender, 1 for each musician |
| [Guitar rig](guitar-rig.md) | Signal | hears their guitar through a factory patch and changes patch, under 2 minutes | **4 steps** (3 to hear it, 1 patch press), works, with jargon on screen | 3 steps (2 to hear it) |
| [Band member following the chart](band-member.md) | Keyflow, following Session | their part's chart follows Session's playback within two taps, under 30 seconds | **blocked** at step 1 when walked, 2026-12-15 (no Keyflow app). There is one now; it doesn't follow Session's playback yet | 2 steps |
| [Light show](light-show.md) | Ignition | their show's first song plays with lights following its sections on the 3D stage, under 10 minutes; DMX to their rig 10 minutes later | **blocked** at step 2 (sign-in wall); the demo has no way to add a rig or a song | 6 steps to the stage; 3 more to DMX |

A step is one deliberate act: a press, a choice, a typed value, a file
dropped. Waiting and reading are not steps; they are the time.

## What we are designing against

- **No launcher.** Each app opens straight into its main UI
  (`docs/apps.md`, "No launchers"). Onboarding never puts a page in front:
  it is the main UI's own **empty state** and a few **hints in place**.
- **Keyflow is the chart app** (owner, 2026-12-15): `apps/keyflow` on
  phone, iPad, desktop and keyflow.fasttrackstudio.app, and built into
  Session as Signal is. Charts, chart sets, transpose, parts, annotations,
  part links, following playback; no audio engine, no sessions. Every part
  link and every "follow the chart" lands in Keyflow.
- **The app tells us what they came for.** Someone who opened Signal came
  for a rig; Ignition, lights; Session, tracks; Keyflow, charts. We ask "what are you here
  to do?" only where an app genuinely serves several people:
  fasttrackstudio.app, and only inside its empty setlist list.
- **One sign-in, and it comes late.** fts-auth is the only sign-in. Nothing
  a person does alone needs it: playing, building a rig, a song, a set.
  Sign-in is asked for at the moment it buys something (saving to the
  account so it's on every device, sending to the band, Planning Center),
  with one line saying what it buys, and returns to exactly where they were.
- **Their data is the account's.** Setlists and songs live in the account's
  vault on the VPS; before sign-in they live on the device and are moved
  into the account on the first sign-in, without asking twice.
  Multitracks stay on Drive's storage servers and are fetched on demand;
  a newcomer's own stems are uploaded there in the background after the
  first song already plays locally.
- **Every DSP runs on iOS**, so every journey's iPhone/iPad path is the same
  path; no "desktop only" detours in the design.

## The first open, for every app

1. **The main UI, with something already in it.** Each app opens on
   demo content that plays: Session on a short demo song (tracks and click),
   Signal on the factory rig, Ignition on a demo song on the 3D stage,
   Keyflow on its chart set list with a demo set open, fasttrackstudio.app
   on its empty setlist list with a demo set beside it.
   The demo is a real item of the app's own (a song, a profile, a show), not
   a tutorial mode, marked **Demo** where its name shows, and removed with
   one press ("Remove the demo") once the person has their own.
2. **One card, "Start here"**, in the main UI's empty area (not a dialog,
   not over the transport): the one or two things this person most likely
   wants next, each a button that does it. It disappears for good when they
   do one of them or press "I'll explore". It never comes back on its own;
   Help ▸ "Show Start here" brings it back.
   In Session on a computer it's built: the example song, the sound (a
   test tone, why the system will ask for the microphone, the input's
   level) and old Studio's settings, when there are any. Settings ▸ Audio
   has the test sound and the meter too, for later.
3. **Hints in place, at most three per app**, each shown once, the first
   time the thing it explains is on screen and the person hasn't used it
   yet (Session's mode switch, Signal's input, Ignition's Rig tab). One
   sentence and a "Got it". Dismissed is remembered per device in the app's
   settings, not per account: a new device is a new first open only for
   hints.
4. **Detection, never a setup wizard.** Audio interface, MIDI controller and
   DMX nodes are found and used with sensible defaults
   (`Automatic` sections in each page); the person is asked only when the
   choice is ambiguous (two interfaces), and the question is shown where the
   choice lives (the transport's output menu, Signal's input, Ignition's
   output), never as a step before the app.

### How they arrived decides the first screen

| arrived by | opens on | Start here offers |
|---|---|---|
| the app on its own (desktop, iPhone, `<app>.fasttrackstudio.app/home`) | the main UI on its demo | that app's journey (below) |
| a share link (`/s/<org>/<token>`) | the shared item, as a guest, in the app that owns its kind (a setlist in fasttrackstudio.app; a rig in Signal; a show in Ignition) | "Add to my library" (asks for sign-in then) and "Open in Session/Signal/Ignition" |
| a part link (from Keyflow, or a lineup sent from fasttrackstudio.app) | Keyflow, on that part of the set: the charts in the part's key | "Download PDF", "Add to my Keyflow"; "Follow" when that set plays in Session |
| Keyflow opened while Session plays on the same network (or with its join code) | Keyflow with "<set> is playing · Follow" | the part picker, then the chart following |
| the landing's "Open <app>" or a store listing with a purpose (`?for=church`, `?for=rehearsal`, `?for=follow`, `?for=rig`, `?for=lights`) | the main UI, Start here pre-picked for that purpose | that journey's first step |
| Planning Center ("Connect FastTrackStudio" in Planning Center, or our Connect) | fasttrackstudio.app's setlist list with the next plans imported | "Open Sunday in Session", "Send charts" |
| a returning device | what it last had open (`docs/apps.md`) | nothing |

The purpose is a word in the URL or the store listing's link, read once by
`opening::parse` (it already reads `?tab=` and `?setlist=`), stored as the
device's `first_purpose`, and never shown as a page.

### Words on screen

The walk found words a newcomer can't know. The rule: a control says what
it does for them, the engineering word only in a tooltip.

| today | becomes |
|---|---|
| Control · Synced · Follow · Full (Session) | **Play here** (Full) · **Play with the band's computer** (Follow) · **Silent remote** (Control); Synced stays an advanced choice in the output menu |
| "Controller · no rig on this computer" (Signal) | "Not playing yet. Load rig to hear your guitar." |
| "MIDI down — open MIDI in Setup" | no light at all until a MIDI device exists; then "Foot controller found" |
| "This Drive is for its orgs' members" (fasttrackstudio.app) | "Sign in to see your team's sets", with the demo set still open beside it |
| "NO VENUE" (Ignition) | "No rig yet · Add your lights" |
| "Session couldn't open: share link isn't there" | "This link was removed or mistyped. Ask the person who sent it for a new one." with Open Session below |

## The integration tests

One opt-in test per journey, in the app crate's one `tests/integration.rs`
(the style guide's one-test-program rule), each
`#[ignore = "integration: <needs>"]`:

| journey | test | crate |
|---|---|---|
| live tracks | `onboarding::live_tracks_for_church` | `apps/session` |
| rehearsal charts | `onboarding::rehearsal_charts` | `apps/keyflow` |
| band member | `onboarding::band_member_follows_the_chart` | `apps/keyflow` |
| guitar rig | `onboarding::guitar_rig` | `apps/signal` |
| light show | `onboarding::light_show` | `apps/ignition` |

`just test-onboarding` runs all five. Each one:

- starts from a **fresh data folder** (a temp dir as `data_dir`, no config,
  no account, no remembered place) and the app's real headless window
  (`studio::harness::Harness` today; each app's own assembly after the
  crate extraction), sized as the journey's device;
- runs on the **deterministic test system**
  (`features/platform/testing/deterministic`): a `ManualClock` as the app's
  clock, the seeded `Executor` for its tasks, and fake I/O for everything
  outside the process (`drive-access-fake` for the vault and storage
  servers, a fake issuer for fts-auth, `signal-performance-fake` for a
  sound card, `dmx-out-fake` for DMX, a fake Planning Center), so a run is
  the same every run and `SEED=<n>` repeats one;
- drives it **as the person does**, by what is on screen (the window's
  tree, `data-*` marks), never by calling actions the UI doesn't show;
- records each step in a `deterministic::Journey` (`step`, and `todo` for
  a step whose feature isn't built), reads the done moment from the app's
  state (a song playing with its click, a part opened, audio through the
  rig, a cue fired on a section), and asserts the step count and the time on
  the `ManualClock` against the journey's budget;
- prints one line, `journey <name>: <n> steps, <t> s (budget <n> steps,
  <t> s); todo: …`, so `just test-onboarding` is also the progress report.

Today every test compiles, is ignored, and fails when run with the steps
still marked `todo`: that list is the gap list in code. A step leaves `todo`
when its gap ships.

## Gaps

Each journey page ranks its own. The ones several share, ranked:

1. **The web apps land behind a sign-in wall** (Session, Ignition):
   `/home` with no account must open the app on its demo, not
   "Sign in to open your setlists". (web thread, small)
2. **Keyflow has no chart sets**, and two journeys start in it. The app is
   built (`apps/keyflow`, desktop, phone and web) and opens on a list of
   charts; sets, parts, part links and following Session are not.
   (Keyflow thread)
3. **`app.fasttrackstudio.app` serves an empty page** and
   fasttrackstudio.app/home is the old combined Studio's site: the hub
   isn't reachable. (FastTrackStudio thread, infra)
4. **Session and Signal's web builds still land on the Overview**, against
   "No launchers". (Session, Signal threads)
5. **First-run state in Session only:** its Start here is
   `apps/studio/src/start_here.rs`, its "seen" one line of the device's
   settings (`started true`). No hints and no `first_purpose` yet, and
   nothing in the other apps. One small crate
   (`features/ui/first-run`: the card, the hint, what's been seen, as a
   contract with a file and a fake store) serves all five apps.
   (shell/ui thread)
6. **The headless harness reads the real clock** (`Instant::now` in
   `Harness::frames`): the tests can't count time until it takes a
   `ClockRef`. (Session thread, owns `apps/studio`)

## Shots

`shots/` holds what the walk saw on 2026-12-15, from the deployed sites in a
fresh headless Chrome profile (`tests/web/onboarding-walk.mjs`), 1280×800
JPEGs at quality 45: 30 shots, about 1 MB. The desktop and iPhone builds
were not walked this pass (their control servers weren't reachable from
this machine); their "today" is read from the code and `docs/apps.md`, and
says so.
