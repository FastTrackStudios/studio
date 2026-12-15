# The Coco mix in Session: what lands, what doesn't

The measuring stick for mixing in Session: open the Coco Jones REAPER mix
(`coco x ibm multi.RPP`, REAPER 7.86, a medley of five songs, 148 tracks,
2,872 items) and play it as REAPER does, everything except the Ozone chain
on the master.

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
| 1 | **Third-party plugin state** | ~100 instances (FabFilter Pro-Q 4 / Pro-C 3 / Saturn 2 / Pro-G / Pro-MB / Pro-DS / Timeless 3 / Pro-R 2, Silencer, KClip3, Valhalla Room / VintageVerb, Seventh Heaven, Soundtoys) | **no** | The engine makes a hosted instance and never loads its saved state (`engine-assembly/src/effects.rs` `hosted`): every plugin would open at its defaults. REAPER's chunk (VST3: a header, then the component and controller states; CLAP: `<STATE`) has to be decoded to the plugin's own bytes. |
| 2 | **VST3 plugin identity** | 60+ VST3 instances | **no** | The importer names a VST3 by its file (`vst3:FabFilter Pro-Q 4.vst3`); the VST3 host finds plugins by class id, so none is found and each plays as a pass-through. The class id is in REAPER's header (`…{56535446…}`). CLAP ids (`clap:com.fabfilter.Pro-Q.4`) already match. |
| 3 | **FX containers** | 72 containers (the phase containers **Rescue · Tone · Relational · Polish** on every drum and vocal track), holding ~60 plugins | **dropped** | `rpp_to_project` drops a container and everything in it. They are Signal's phases by name: each track's chain should open as a Signal chain with these phases. |
| 4 | **Drum replacement: JS drumtrigger → ReaSamplOmatic5000** | 8 `midi/drumtrigger` (kick, snare, three toms) feeding 5 RS5K samplers, plus 3 ReaSynth (sub, tom fundamentals) | **no** | Cockos plugins exist only inside REAPER and there's no JS host. Needs Signal blocks: an audio-to-MIDI trigger, the sampler (`fts:sampler` exists) loaded with RS5K's sample and settings, and a sine/synth voice for ReaSynth. |
| 5 | **JS effects' names** | 11 top-level JS | **fixed** (#1256) | REAPER writes a JS path bare (`<JS midi/drumtrigger ""`); the reader took only a quoted one, so every JS had an empty id and was left out. They import now; they still don't play (#4, #6). |
| 6 | **Other JS** | 2 `utility/volume_pan_sample_accurate_auto`, 2 `delay/time_adjustment` | **no** | Map to Signal's gain/pan and a delay (sample-accurate). |
| 7 | **Sidechains into plugins** | 7 tracks at 4 channels; receives into channels 3/4 for Pro-C 3, Pro-G and Silencer (kick/bass, snare/toms, BGVs/lead) | partly | The graph sends channels 3+ to the first effect with a `key` input only; REAPER's per-plugin pin maps (63 `IN_PINS`) aren't read, and keyed plugins inside containers can't be reached (#3). |
| 8 | **Item volume envelopes** | 4 items ("coco slates", 5,121 points each: the separated slate's ride) | **dropped** | The importer says "no target", but `automation::Target::ItemVolume` exists. Map item `VOLENV` to it. |
| 9 | **VST2 plugin** | 1 Seventh Heaven (VST2) | **no** | No VST2 host. Swap to its VST3 (same vendor state isn't guaranteed). |
| 10 | **Fade shapes** | 5,644 fade ends (all shape 1; 44 automatic crossfades) | imported, straight | Fades are kept as straight lines; shapes aren't played. 10 ms fades: little audible; crossfades: audible. |
| 11 | **Items too short to be** | 2 items (71 ms) on tom T2 | **dropped** | "no item can be that": check the length rule. |
| 12 | **FX parameter envelopes** | 2 (Timeless 3 sync/offset on Throw, one point each) | **missing** | Not among the 16 imported lanes and not reported. Each is one constant point here, so harmless for Coco; it matters for any real plugin automation. |

## What lands

| Feature | Used in Coco | Works in Session? |
|---|---|---|
| Tracks, folders (42 folder parents, 3 levels deep), no-parent-send (19) | 148 tracks | imported |
| Audio items: position, offset, rate, mute (576 muted), timebase | 2,870 of 2,872 | imported |
| Sends and receives, pre-FX (5) and post-fader (48), level, pan | 53 | imported; sidechain caveat (#7) |
| Track volume envelopes (linear and square points) | 13 lanes, 1,097 points | imported |
| Trim volume envelopes (`VOLENV3`) | 3 lanes, 93 points | imported |
| Tempo map (8 points, gradual changes across five songs) | 1 | imported |
| Markers and regions (on ruler lanes) | 95 | imported |
| Groups (`GROUP_FLAGS`) | 10 tracks | imported |
| Track automation modes | all `trim/read` | imported |
| Fixed lanes (`FIXEDLANES`): one track uses lanes (an audition rack) | 1 track, 7 items on lanes | imported |

Not used in this mix, so not measured here: takes and swipe comps,
stretch markers, take FX, pan/width/mute/send envelopes, automation items,
VCAs. The Crescendum workflow (step 4) needs them from scratch.

## Next

1. Null test against REAPER (after the owner saves and closes it).
2. Fixes, in the order above: #8 and #12 (importer bugs) first, then #2 and
   #1 (plugins load as themselves, with their settings: most of the mix),
   then #3 (phases), #4 and #6 (Signal blocks for REAPER's own effects),
   #7, #10.
