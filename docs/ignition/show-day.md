# Show day: Ignition at JT's Senior Recital (Saturday 2026-12-12)

Ignition runs the lights alone on **voyager** (the show Mac), following
Ableton Live on the same Mac; Live plays the tracks. Studio stays installed
as the backup. Back to [the guide](README.md).

| What | Where |
|---|---|
| The app | `/Applications/Ignition.app` once installed; staged at `/Volumes/dev-drive/studio-builds/ignition-<commit>/` |
| The launcher | `Ignition Recital.command` (beside the staged app; copy it to the Desktop) |
| The songs | `/Volumes/dev-drive/studio-data/recital/{Songs,Setlists}` (setlist id `recital`, each song's show embedded in its session) |
| The DMX | USB, `/dev/cu.usbserial-B003M6ML` (universe 1) |
| The phone's link | port 47710, pass in `~/Library/Application Support/studio/lights-link.pass` |
| The log | `~/Library/Logs/studio/ignition-recital.log` |
| The backup | Studio `6572a8f88`, `/Applications/Studio.app`, `~/Desktop/Studio Recital.command` |

## Install (when the owner says)

Ignition sits beside Studio; nothing replaces `/Applications/Studio.app`.

```sh
B=/Volumes/dev-drive/studio-builds/ignition-<commit>
cat "$B/COMMIT"; (cd "$B" && shasum -a 256 -c SHA256SUMS)
ditto -x -k "$B"/Ignition-*-macos-arm64.zip /Applications/      # makes /Applications/Ignition.app
cp "$B/Ignition Recital.command" ~/Desktop/                      # replaces the Dec 10 one
spctl -a -vv -t exec /Applications/Ignition.app                 # "accepted, Notarized Developer ID"
```

Without installing, the staged launcher runs the `Ignition.app` beside it.

## Launch

1. **Quit Studio** (its window, or `kill <pid>` of
   `/Applications/Studio.app/Contents/MacOS/studio`). Ignition and Studio
   share Live's follow, the USB DMX port and port 47710; the launcher refuses
   to start while Studio runs.
2. Plug in the USB DMX interface (Ignition also finds it within a second if
   it comes later).
3. Open **Live** with the recital set, Studio Link on.
4. Double-click `Ignition Recital.command`. Keep its Terminal window open.
   Ignition opens maximized on the recital's Overview: no track audio,
   following Live on this Mac, sACN and USB DMX out, the 3D stage.

## Soundcheck checks

Each takes seconds; do them in order.

| Check | Looks right when |
|---|---|
| Follow | The mode chip reads the song Live is on (not "waiting for Ableton"); press play in Live and the playhead moves with it |
| Song change | Jump Live into the next song's arrangement: Ignition's song changes and that show plays |
| Lights | The rig lights in a song; the stage view matches the rig |
| Stop, then play | Stop Live, then play: the rig comes back, not dark |
| Busk | Console: one Live/Queued/Blind badge top right; a look and **Go** changes the rig; Black out darkens it; Walk-in between songs |
| Phone | iPhone Ignition (TestFlight 26.12.2): link to voyager with the pass; its Console shows voyager's busk and a press lands on the rig |
| Log | `tail ~/Library/Logs/studio/ignition-recital.log`: no repeated errors |

## If something goes wrong

- **No lights, Ignition looks fine:** the USB interface (unplug, replug;
  it's looked for every second). Then the rig's power and DMX chain.
- **Not following Live:** Live's Studio Link device on; Live playing; the
  chip says "waiting for Ableton" until it hears it.
- **A song's show wrong or dark:** busk it (Console: look, energy, Go) and
  carry on; fix after the show.
- **Ignition hangs or quits:** run the launcher again (about 10 s to
  open). What the rig shows while no program sends depends on the USB
  interface (most hold the last frame); check it at soundcheck by quitting
  Ignition once.
- **Fall back to Studio** (the backup, everything as Tuesday's rehearsal):
  quit Ignition (`kill <pid>` of `…/Ignition.app/Contents/MacOS/ignition`),
  double-click `~/Desktop/Studio Recital.command`. Studio 6572a8f88 plays the
  same shows from the same songs folder, with the same DMX and phone link.

## What was proven before the show

On battleship, headless, against copies of the Drive vault's shows (sidecar
form) and of voyager's songs (embedded form, the same lighting item for item):

| Check | Test | Result (2026-12-11) |
|---|---|---|
| The set opens in Ignition, Open goes into its view | `home.rs` | pass |
| Every song (all 18) followed from Live and lit | `show.rs` (both forms) | 18 of 18 followed and lit |
| Song changes from Live switch the show | `show.rs` | each song switched in 3 to 10 s |
| Stop then play doesn't leave the stage dark | `show.rs` | lit again |
| Each song plays its reference on Ignition's own clock | `own_clock.rs` | 18 of 18: reference files there, hearing "reference", playing, lit |
| Follow Ableton locks; sACN on universe 1; the link's Black out | `recital.rs` (both forms) | pass, followed in under 1 s, a press lands in under 2 s |
| Busk over the link: Queued waits, GO lands, Black out | `busk.rs` | pass with the recital; with no set the busk answers but nothing goes out (a desktop with no song has no venue) |
| One Live/Queued/Blind badge on every tab | `badge.rs` | pass |
| A seek lights the show's state there | `seek.rs` | pass |

Not proven here: the USB DMX interface itself (only its encoder's tests),
the phone on voyager's network (the link is proven on localhost), and the
3D stage window. Those are the soundcheck's.

To run them again on battleship:

```sh
scripts/ignition/recital-library.sh /run/media/Development/vaults/studio-demo/recital-songs \
    <a copy of voyager's studio-data/recital> target/recital-check/sidecar/library
IGNITION_RECITAL=$PWD/target/recital-check/sidecar/library \
IGNITION_RECITAL_EMBEDDED=$PWD/target/recital-check/embedded/library \
    direnv exec . cargo test -p ignition --features showcase -- --nocapture --test-threads 1
```

The follow tests bind UDP 9000 (Studio Link's transport port, fixed): with
another Studio or Ignition running on the machine they can't follow. On a
loaded machine run them one at a time.
