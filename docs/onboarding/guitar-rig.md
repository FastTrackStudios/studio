# Guitar rig

**Who.** A guitarist who downloaded Signal to be their rig: at home first
(a laptop or an iPad and an audio interface, headphones), then on stage
with a foot controller. Knows pedals and amps; may own NAM captures; doesn't
know our words (profile, stack, scene, patch, macro).

**Done.** They hear their guitar through a factory patch, and change to
another patch, in **under 2 minutes** from the first open. Then, later and
not part of done: their own capture loaded, a patch saved, a footswitch
assigned.

**App.** Signal (desktop, iPad, web); every DSP runs on iOS, so the iPad is
the same path.

## Today (walked 2026-12-15)

The web build at signal.fasttrackstudio.app, fresh profile, no account.

| # | the person does | the screen | stuck? |
|---|---|---|---|
| 1 | landing → **Open Signal** | the rig screen at once, the factory **Worship** profile loaded, its stacks and patches in the sidebar, the chain in the middle, the switches below ([j3-02](shots/j3-02-signal-home.jpg)) | no: this is the design's shape already |
| 2 | **Load rig** | the browser asks for the microphone; the rig runs; the input menu fills ([j3-05](shots/j3-05-load-rig.jpg)) | "Controller · no rig on this computer", "Practice · this browser / Live · Signal app", "MIDI down", "Audio down", "Chrome on Linux holds a large output buffer" are all on screen before this press |
| 3 | pick their interface in **Input** | the guitar is heard through Clean | — **done** after a patch press (switch 2) |

**Today: 3 steps, done reached** (plus one patch press). What slows them:
the words above, a "Load the rig to pick an input" menu that can't be used
before Load, no input level shown beside the menu so they can't tell the
guitar is arriving, and no "plug in" moment: if the interface's input 2 is
the guitar, Input 1 is silent and nothing says so. `/demo` lands on a
setlist's Overview, not the rig ([j3-03](shots/j3-03-signal-demo.jpg)),
against "No launchers". NAM captures: the browser tab lists them only for
the factory; adding a `.nam` file of their own was not found in the UI.

Desktop and iPad (read from the code, not walked): the desktop opens on the
rig with its profile (`docs/apps.md`); the iPad's first launch is given the
made-up set (`apps/signal` `phone` feature) and lands on the launcher's
pages.

## The shortest path (designed)

| # | screen | they do |
|---|---|---|
| 0 | the rig screen, factory profile loaded (as today), with one primary button in the top row: **Plug in and play** | (nothing) |
| 1 | — | press **Plug in and play** (the browser/OS asks for audio input once) |
| 2 | the rig runs; an input strip appears where the button was: each input of the default interface with a live meter, the one with signal picked automatically after 2 s of playing ("Hearing input 2 · Change") | play a chord: the meter moves, the patch is heard — **heard** |
| 3 | hint on the switches: "Press a switch (or 1–5) to change patch" | press **Crunch** — **done** |

Later, each one step from where they are:

- **Your own capture:** drag a `.nam` (or IR `.wav`) onto the amp block;
  it becomes that block's capture, named from the file, saved in the
  account library when signed in.
- **Save a patch:** **Save** in the top row saves the changed patch;
  **Save as new** asks only for a name.
- **Footswitch:** a foot controller found shows "Foot controller found ·
  Learn switches"; one press per switch.
- **Words:** a stack is "a song or a sound family", a patch "one sound";
  the sidebar says "Sounds" and "Songs", the engineering names in tooltips.

**From a share link.** A rig link (a profile and its closure) opens in
Signal as a guest with that rig loaded; **Plug in and play** works at once;
**Add to my library** asks for sign-in. **From the store** (`?for=rig`):
same as the first open.

## Automatic

- **Input:** the default interface; the input with signal picked by level;
  mono guitar to both outputs.
- **Buffer:** the smallest buffer without xruns, found in the first 5 s
  (the round-trip number kept, the explanation in Setup).
- **Output level:** the rig's output starts at −12 dB, a quiet first sound.
- **MIDI:** a foot controller's notes/CCs offered for Learn; no MIDI light
  until there is a MIDI device.
- **Practice vs Live:** Practice on this device; Live only when a Signal
  app on another machine is found on the network, offered then.

## Empty states and hints

| where | empty | the button |
|---|---|---|
| no input device (a laptop with none, an iPad with no interface) | "No audio input found. Plug in your interface, or use the built-in mic to try it." | **Use built-in mic** |
| a stack with no patches (user cleared) | "No sounds in this song yet" | **Add a sound** |
| a block with no capture | "Drop a .nam or IR file here" | **Choose file** |
| profiles list, only factory | "Your rigs appear here" | **Save this rig as mine** |

Hints, once each: the switches (above), the amp block ("Drop your own NAM
capture here"), Save ("Saved on this device · Sign in to have it on your
other devices").

## Integration test

`apps/signal/tests/integration.rs`, `onboarding::guitar_rig`,
`#[ignore = "integration: Signal headless on a fresh data folder with a fake sound card"]`.

- **Arrange:** a fresh data folder (the factory installed by the app on
  first launch, as today); `signal-performance-fake` as the sound card with
  2 inputs, input 2 carrying a synthetic guitar note; `ManualClock` +
  `Executor`.
- **Act:** Signal's window headless at 1280×800 (and an iPad size in a
  second case, same test body); Plug in and play; let the clock run 2 s;
  press switch 2.
- **Assert:** input 2 was picked; the output carries the processed note
  (non-silent, not equal to the dry input); after the press, the patch is
  Crunch and the output changed.
- **Record:** steps (budget 2 to heard, 3 to done), time (budget 120 s).

## Gaps, ranked (each a small PR)

| # | gap | owner |
|---|---|---|
| 1 | **Plug in and play:** one primary button for Load rig; the jargon line and "Controller" text removed until it means something | Signal thread |
| 2 | the input strip with live meters and auto-pick by level | Signal thread |
| 3 | no MIDI/Audio "down" lights before a device exists; Chrome-on-Linux buffer note moved into Setup | Signal thread |
| 4 | `/demo` and the iPad land on the launcher's Overview: open on the rig | Signal thread |
| 5 | drop a `.nam`/IR on an amp/cab block to use it | Signal thread |
| 6 | switch hint and keys 1–5 for patches | Signal thread |
| 7 | sidebar words: Sounds and Songs | Signal thread |
| 8 | buffer found automatically in the first seconds | Signal thread |
| 9 | Save this rig as mine → the account library on sign-in | Signal thread + Drive |
| 10 | Signal's window in a headless harness with `ManualClock` and the fake sound card (its tests use the studio harness today) | Signal thread |

**Top 5:** 1, 2, 3, 4, 5.
