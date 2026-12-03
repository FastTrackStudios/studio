# Out of the Black (Royal Blood): the old show, and what came across

The JT recital's show for the song, as old Studio (`6985ad98f`) had it, and
its translation into lighting items on a lighting track. No audio anywhere:
the show syncs to the song's tempo map, sections and hit timings.

## The old show

| Part | What | Count |
|---|---|---|
| Song file | `data/songs/jt-recital/out-of-the-black.json` (2.6 MB; here packed, 24 KB) | |
| Sections | Count In (2 bars) … END, end to end in 4/4; `OUT OF THE BLACK` is 16.75 bars, so bar 19 is 3/4 | 21 sections, 215.75 bars |
| Cues | one cue list, each cue at a section-relative place; 25 block, 14 don't ("· lift" cues track the cue before) | 39 |
| Cue recipes | static steps on a role (`Dimmer`, `Color` (a scheme slot or a colour), `FocusPoint`, `Split`), effects on a role (7 with a length in bars), profile looks | 211: 134 steps, 62 effects, 15 looks |
| Effects used | lightning, meteor, ballyhoo, paparazzi, colour fire, can can, pair/quarter chase, chase eighths, dual scanner, cross, comet, pan sweep, random strobe, strip strobe, blinder chase, sway, circle breathe, strip chase, strobe burst | 20 kinds |
| Fades | 0 s on 30 cues; 0.3 to 4 s on 9 (those 9 have no per-class timing) | |
| Hits | one-shot triggers (`once`, `Delta` dimmer bumps, at the Song master), on roles, unions of roles and halves of the stage (`x < 0`, `x > 0`); generated from the drum stems | 1,095 (1,023 two-step bumps, 72 seven-step pulses) |
| Markers | kick 509, snare 285, crash 42, tom 41, stop 5: the hits' source | 882 |
| Library | the song's: palette `Out Of The Black` (Primary Red, Secondary Deep Amber, Accent Amber, Tertiary Deep Red, White Warm White, White 2 Open White) and 3 looks (hits on blackout / on ember / on red blackout); the set's `library/jt-recital.json` under it; the profile `ignition.ig-profile` (139 effects, looks, roles) under that | |
| Rig | Room 138 (CBU), the 33-channel mobile rig: 4 towers (24 RGBW lamp cells + whole-tower channels), 4 tower movers (pan/tilt 16-bit, colour wheel, strobe), 8 tree pars, 2 wall bars (16 lamp cells), house/audience lamps multipatched, rock strips; 72 patch records, 60 fixture records | 296 DMX channels in use, universe 1 |
| Roles bound | Key, Fill, Wash, Back, Floor, Bars, Movers, Audience (and Beams, Drums, House, Spot, Stage, Vocal unused here) | 8 used |
| Clock | the recital reference's warp markers: 159 bpm to audio 265.4 s, then 152.1, 157.0, 156.0; the song beat = clip beat + 4; audio 0 s is song beat 7.625 | 324.123 s |

How the old engine made DMX: the old visualizer's playback (`ignition-viz`
`playback.rs`, `tick_playback`) held the cue list as the Song playback;
each frame it pointed the player at the song position (`seek`), advanced the
trigger bus, summed the ringing hits over the cue's output (dimmer HTP within
a class, everything else latest), solved colour intents per fixture and
encoded through the venue's patch (`show.rs` `apply_output`). Effects ran on
song seconds at a constant 159 bpm (the recorder's `secs_of`).

## The goldens

`features/lighting/shared/lighting-data/data/goldens/`: every frame of the
song at 40 Hz from old Studio's own engine, 12,965 frames, deterministic,
204 KB stored. See its README for the command.

## The translation (`show-import`)

One lighting item on a lighting track, `Out Of The Black · lights`:

| Lane | Clips |
|---|---|
| Looks | a look clip per cue that names a look (15) |
| Key, Fill, Wash, Back, Floor, Bars, Movers, Audience (each targeting its role) | a preset of kind set per cue that lights the role: its colour, position, level and the effects riding on it; a cue that doesn't block makes clips that track the one before on their lane, and the roles it doesn't touch run on through it; a cue's fade is the clip's fade in (a crossfade from the clip before) |
| Hits 1–15 | each hit an effect clip on its own target, the effect an FX palette in the show's library that fires once (the 1,095 hits as 2 shapes ... named `bump NN%` / `pulse 7: …`) |

Around it: the tempo map from the warp markers (count-in at 159 from beat
0, a 3/4 bar at bar 19), the 39 cue names as markers, the 21 sections as
regions, the venue's patch (lamp by lamp) and the show library.

| | Old | Carried | Not carried |
|---|---|---|---|
| Cues | 39 | 39 | |
| Recipes | 211 | 211 | |
| Effects | 62 | 62 | |
| Looks | 15 | 15 (one listed, below) | |
| Hits | 1,095 | 1,095 | |
| Sections | 21 | 21 (regions) | |
| Drum markers | 882 | | the authoring's input, not lighting (the hits made from them are carried) |

Listed as not carried exactly: cue `· Hook (2) lift blackout`'s look over
what it tracks (the looks lane is under the role lanes, so the roles it
keeps from the cue before stay over its look).

The session: `fixtures/out-of-the-black.session` (written by
`examples/import_old_song.rs`), the project round-trips through it.

## The proof (show-import's tests, light-frames' tests)

| Comparison | Exact frames |
|---|---|
| Translated items vs the old cue list (same evaluator maths, fades left out) | 12,965 / 12,965 |
| Old cue list on the rewrite vs the golden, up to the first tempo change (audio 265.4 s) | 10,009 / 10,617 |
| Translated items (fades carried) vs the golden, the same span | 9,775 / 10,617; 9,728 / 10,357 outside the 53 fade windows |
| After the first tempo change | 801–924 / 2,348 |

Stated differences, each with its reason:
- **Fades** (10 cues, 0.3–4 s): carried as written; old Studio's recorder never ran a fade (it froze the player at the song's time).
- **After audio 265.4 s:** old Studio held every effect at 159 bpm while the song slowed to 152–157; the new model follows the tempo map.
- **Frames 0–5, the trees:** old Studio took cue 0 before laying the libraries (its colours missing); the rewrite doesn't.
- **The rest (about 600 frames, a few channels each)** is the ported evaluator's, shared by cue list and items: fine pan/tilt bytes and single-frame edges.

Safety: old Studio's show has a fixture over 3 Hz in 17 stretches (45 s); played through the safety stage (the engine's default), none.

## Watching it

`devenv shell -- scripts/watch-show.sh`: the engine plays the session and sends its DMX as sACN to this machine; `stage-viz` shows what arrives (its only input is the wire).
