# The Coco mix in Session: what lands, what doesn't

The measuring stick for mixing in Session: open the Coco Jones REAPER mix
(`coco x ibm multi.RPP`, REAPER 7.86, a medley of five songs, 148 tracks,
2,872 items) and play it as REAPER does, everything except Ozone (one
instance, on the MIX BUS track).

Session's machine is battleship (Linux). The project is copied there,
read-only from the Mac it was made on, to
`~/studio-data/coco-session-test/` (the root disk).

How this was measured: the file, copied (the original is never touched),
run through the importer Session uses (`rpp_to_project::open`, through
`project::ProjectState::apply_all`) by the probe test
`RPP_FILE=<file> cargo test -p rpp-to-project --test open_one -- --nocapture`,
and read against the engine's code for what plays. The counts are the
project's own tracks: the file's SWS snapshots hold copies of every track
and are left out of them.

**Status words:** *works* (imported and played), *imported, not played*
(the document holds it, the engine doesn't play it), *dropped* (left out
on open, reported), *missing* (left out without a word).

## Worst first

| # | Feature | Used in Coco | Works in Session? | Gap |
|---|---|---|---|---|
| 1 | **Third-party plugin state** | ~100 instances (FabFilter, Valhalla, Silencer, KClip3, Seventh Heaven, Soundtoys) | **fixed** (#1292), to verify by ear | The importer decodes REAPER's chunk (VST3: header, component, controller; CLAP: `<STATE`) into the bytes the host loads, and the engine loads a block's state when it makes the instance (it never did). Every top-level VST3 and CLAP in Coco decodes except Ozone's. Still missing: a plugin's state saved back into the session when it's changed in Session. |
| 2 | **VST3 plugin identity** | 60+ VST3 instances | **fixed** (#1292) | A VST3 is now named by the class id in REAPER's header (`vst3:ED57BD72…`), which is how the VST3 host finds it. |
| 3 | **FX containers** | 72 containers (**Rescue · Tone · Relational · Polish** on every drum and vocal track), holding ~60 plugins | **fixed** (#1292), flat | A container's effects play in the chain, in order, bypassed with it. Next: open them as Signal phases (needs hosted plugins to run inside a Signal chain), and the 7 four-channel containers' own pin routing. |
| 4 | **Drum replacement: JS drumtrigger → ReaSamplOmatic5000** | 8 `midi/drumtrigger` (kick, snare, three toms) feeding 5 RS5K samplers, plus 3 ReaSynth (sub, tom fundamentals) | **no** | Cockos plugins exist only inside REAPER and there's no JS host. Needs Signal blocks: an audio-to-MIDI trigger, the sampler (`fts:sampler` exists) loaded with RS5K's sample and settings, and a sine/synth voice for ReaSynth. |
| 5 | **JS effects' names** | 11 top-level JS | **fixed** (#1256) | REAPER writes a JS path bare (`<JS midi/drumtrigger ""`); the reader took only a quoted one, so every JS had an empty id and was left out. They import now; they still don't play (#4, #6). |
| 6 | **Other JS** | 2 `utility/volume_pan_sample_accurate_auto`, 2 `delay/time_adjustment` | **no** | Map to Signal's gain/pan and a delay (sample-accurate). |
| 7 | **Sidechains into plugins** | 7 tracks at 4 channels; receives into channels 3/4 for Pro-C 3, Pro-G and Silencer (kick/bass, snare/toms, BGVs/lead) | partly | The graph sends channels 3+ to the first effect with a `key` input only; REAPER's per-plugin pin maps (63 `IN_PINS`) aren't read, and keyed plugins inside containers can't be reached (#3). |
| 8 | **Item volume envelopes** | 4 items ("coco slates", 5,121 points each: the separated slate's ride) | **fixed** (#1300) | The audio item player already followed an item's volume, pan and mute curves; the importer now maps a take's `VOLENV`, `PANENV` and `MUTEENV` to them. |
| 9 | **VST2 plugin** | 1 Seventh Heaven (VST2) | **no** | No VST2 host. Swap to its VST3 (same vendor state isn't guaranteed). |
| 10 | **Fade shapes** | 5,744 fade ends (5,700 shape 1, 40 `1.1` on automatic crossfades) | **fixed** (#1310, #1333) | Shapes play as REAPER draws them at curve 0 (measured from its renders), `1.1` too: a quartic close to equal power. The curve (field 6) isn't carried; Coco bends none. |
| 11 | **Fades longer than their item** | 2 items (71 ms) on toms T2 and T3 | **fixed** (#1327) | Their fades are cut as REAPER plays them (fade in kept, fade out over what it leaves; measured), not left out. |
| 12 | **FX parameter envelopes** | 2 (Timeless 3 sync/offset on Throw, one point each) | **missing** | Not among the 16 imported lanes and not reported. Each is one constant point here, so harmless for Coco; it matters for any real plugin automation. |

## Every plugin, on battleship

The mix was made on macOS. On battleship, FabFilter's and Valhalla's
Windows builds run through yabridge (VST3 and CLAP); a plugin state saved
on the Mac loads in them (the same class ids and state format). The rest
need a Signal block in their place, or a Mac to host them.

| Plugin | Instances | Where, and what for | On battleship | Plan |
|---|---|---|---|---|
| FabFilter Pro-Q 4 (VST3 25, CLAP 8) | 33 | every track's EQ: in the Rescue/Tone phases and on buses | yabridge VST3 + CLAP | host it, its state loaded |
| FabFilter Pro-C 3 | 16 | Tone and Polish compression: kick In/Out/Sum, snare Top/Bottom, toms, Drums bus, Bass, Acoustic, the lead (coco slates) | yabridge VST3 + CLAP | host it |
| FabFilter Saturn 2 (VST3 4, CLAP 3) | 7 | colour: Drums, kick Sum and Sub, tom Fund, Bass, Acoustic, the lead | yabridge | host it |
| FabFilter Timeless 3 (VST3 3, CLAP 1) | 4 | the vocal delay returns Slap, Short, Long, Throw | yabridge | host it |
| FabFilter Pro-G (CLAP) | 2 | gating the kick Sub and tom Fund synths | yabridge | host it |
| FabFilter Pro-MB | 2 | Relational phase on Bass and INST BUS | yabridge | host it |
| FabFilter Pro-DS | 1 | de-essing the lead (coco slates) | yabridge | host it |
| FabFilter Pro-R 2 (CLAP) | 1 | on the Throw return | yabridge | host it |
| Valhalla Room, VintageVerb | 2 + 2 | Kick Ambient and Snare Room (Room); Snare Plate and Tom Gated Verb (VintageVerb) | yabridge VST3 | host it |
| **Black Salt Silencer** | 6 | bleed removal in the Rescue phase: kick in/out, snare top/bottom, toms 2 and 3 | **none** | `fts:gate` (Drum mode) as a stand-in; its decision is a spectral gate, so it won't null |
| **Kazrog KClip3** | 3 | clipping in the Polish phase: Drums, kick Sum, Bass | **none** | `fts:limiter` as a clipper (or Saturn 2's clip) |
| **LiquidSonics Seventh Heaven** (VST2 1, VST3 1) | 2 | the vocal Long verb, the Acoustic verb | **none** | `fts:reverb`, or Pro-R 2 / Valhalla, matched by ear |
| **Soundtoys Decapitator** | 1 | the vocal Drive return | **none** | `fts:saturation` |
| **Soundtoys Little AlterBoy** | 1 | the vocal octave-down return (Oct-) | **none** | `fts:pitch`, -12 semitones |
| Cockos JS `midi/drumtrigger` | 8 | triggers from kick, snare and toms | REAPER only | `fts:drum-trigger` |
| Cockos ReaSamplOmatic5000 | 5 | kick, snare and tom samples, played by the triggers | REAPER only | `fts:sampler`, one sample each, RS5K's settings carried |
| Cockos ReaSynth | 3 | tom fundamentals (Fund) | REAPER only | `fts:synth`, a sine |
| Cockos JS `delay/time_adjustment` | 2 | lining up kick In and the separated stems | REAPER only | `fts:delay`, its time in samples, dry off |
| Cockos JS `utility/volume_pan_sample_accurate_auto` | 2 | overhead L/R level and pan | REAPER only | a gain and pan block |
| iZotope Ozone 12 | 1 | mastering on MIX BUS | none | out of scope: bypassed in every comparison |

Hosting on macOS (airlock) is the fallback for the five plugins with no
Linux build; the Signal blocks above come first, as Crescendum will be
mixed with them anyway.

## What lands

| Feature | Used in Coco | Works in Session? |
|---|---|---|
| Tracks, folders (42 folder parents, 3 levels deep), no-parent-send (19) | 148 tracks | imported |
| Audio items: position, offset, rate, mute (576 muted), timebase | 2,870 of 2,872 | imported |
| Sends and receives, pre-FX (5) and post-fader (48), level, pan | 53 | imported; sidechain caveat (#7) |
| Track volume envelopes (linear and square points) | 13 lanes, 1,097 points | imported |
| Trim volume envelopes (`VOLENV3`: INST BUS, VOX BUS, Vox FX) | 3 lanes, 93 points | **fixed** (#1309): opened as unplayed by-name lanes and the engine played no trim; both now |
| Tempo map (8 points, gradual changes across five songs) | 1 | imported |
| Markers and regions (on ruler lanes) | 95 | imported |
| Groups (`GROUP_FLAGS`) | 10 tracks | imported |
| Track automation modes | all `trim/read` | imported |
| Track and master FX switched off (`FX 0`, `MASTER_FX 0`) | | imported as the chain's bypass (#1296) |
| Fixed lanes (`FIXEDLANES`): one track uses lanes (an audition rack) | 1 track, 7 items on lanes | imported |

Not used in this mix, so not measured here: takes and swipe comps,
stretch markers, take FX, pan/width/mute/send envelopes, automation items,
VCAs. The Crescendum workflow (step 4) needs them from scratch.

## The null test, dry

Both renders on battleship, 48 kHz float, 30.5–958.71 s (REAPER's render
range): REAPER 7 under Xvfb from a copy with every effect chain taken out
and the master's off; Session's engine (`engine open`, `engine render`) on
the same copy. `compare.py` (level, octave bands, lag, least-squares gain,
residual over the whole and per 10 s window).

| Session build | Level, B−A | Bands B−A | Residual (whole) | Worst 10 s |
|---|---|---|---|---|
| main at #1297 | +0.96 dB RMS | +0.3 to +2.1 dB (mids) | −14.5 dB | −8.1 dB @620 s |
| + #1300 (take envelopes: the lead's slate ride) | +0.42 dB | | −22.9 dB | −15.5 dB @340 s |
| + #1309 (trim envelopes), #1310 (fade shapes) | 0.00 dB | 0.00 dB in every band | −52.9 dB | −20.7 dB @140 s |
| + #1321 (volume envelopes along the fader, REAPER's `VOLTYPE 1`) | 0.00 dB | 0.00 dB | −56.9 dB | −41.4 dB @220 s |
| + #1326 (media offset rounded once against the position) | 0.00 dB | 0.00 dB | −63.7 dB | −47.6 dB @240 s |
| + #1327 (fades longer than their item) | 0.00 dB | 0.00 dB | −76.1 dB | −57.9 dB @140 s |
| + #1333 (REAPER's automatic crossfade shape `1.1`) | 0.00 dB | 0.00 dB | **−97.9 dB** | −75.4 dB @920 s |

Lag: none, to a tenth of a sample, in every window. Most of the song nulls
to −122 dB: float precision, the same samples. Rendered one top-level folder at a time (the others' items
taken out), every group lined up with the same 320–340 s window (the
trim ride), Unsorted nulled to −154 dB and Acoustic to −76 dB before the
fixes.

Left: one 19 ms spot at 927.58 s, where the two halves of the lead's
slate ride cross (a 10 ms linear automatic crossfade, the same media and
the same item volume envelope on both): Session is up to 4 % low from the
second item's start until 9 ms after the first ends. Not yet explained.

What REAPER showed along the way, each measured from its own renders and
kept in the tests that pin them: a volume envelope's `VOLTYPE 1` joins its
points along the fader (`k(x³ + x⁶)`, read from `ScaleToEnvelopeMode`);
the trim envelope is `VOLENV3`; a fade's shape is `FADEIN`'s first field
and its curve the sixth, and `1.1` there (automatic crossfades) is
`(π/2)x + (4 − 5π/4)x² + (π − 4)x³ + (1 − π/4)x⁴` (`5.1` plays as 6, other
tenths as their whole number); fades longer than their item are cut, the fade
out first; an item's media offset is rounded once against its position.

## Plug-ins, one at a time

Each plug-in instance from the mix, alone on a track of white noise,
rendered by REAPER (under Xvfb) and by Session's engine with plug-ins
hosted (`engine serve --plugins ~/.clap/yabridge`, #1335), both through
yabridge on battleship; residual against REAPER's render:

| Plug-in | Format | Residual |
|---|---|---|
| Pro-Q 4 | CLAP and VST3 | none (bit for bit) |
| Saturn 2 | VST3 −119 dB, CLAP −117 dB | float precision |
| Pro-C 3 (kick Sum, keyed) | VST3 | silent in both (it waits for its key) |
| ValhallaRoom, ValhallaVintageVerb | VST3 | **−28 dB, −30 dB**: the same level, but the wet sound differs, more with frequency (−29 dB below 200 Hz, uncorrelated above 12 kHz). Each host is deterministic, and Session's doesn't change with its block size or with VST3's offline process mode. REAPER's own changes a little (−48 dB) when the item moves on the timeline. Not explained. |
| Pro-G | CLAP | REAPER hangs loading it here (after yabridge has initialised it) |

REAPER on battleship also hangs on the first Pro-Q 4 CLAP of the whole
mix (kick Sum), which renders alone in 8 s. It hung while Session's
engine was hosting plug-ins in the same Wine prefix, so the next try is
REAPER alone.

`engine render --seconds n` renders whatever the transport is doing: after
`engine play`, the song; stopped, silence. `engine render` with no
seconds plays the song from the start. The command waits for it however
long it takes (#1340): the mix with its plug-ins renders at about 0.15×
real time.

## Next

1. The full mix, with the plug-ins both hosts can play and the rest
   bypassed and offline in both (`coco-render-hostable.RPP`), then the
   Mac reference render on the show machine once the owner has saved and
   closed REAPER there.
2. #4 and #6 (Signal blocks for REAPER's own effects), #7, #3 (phases),
   #9, #11, #12.
