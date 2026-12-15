# Out of the Black (Royal Blood): the recital show, and what came across

The JT recital's show for the song: the version generated from the song's
stems on voyager (commit `f2941105`, "the recital show on voyager", never
pushed; T3 thread "Ignition Light Show for Senior Recital"), which replaced
old Studio's earlier one (`6985ad98f`). Translated into lighting items on
lighting tracks. No audio anywhere: the show syncs to the song's tempo map,
sections and hit timings.

## The show

| Part | What | Count |
|---|---|---|
| Song file | `data/songs/jt-recital/out-of-the-black.json` (3.8 MB; here packed, 60 KB), written by `tools/shows/out_of_the_black.py` from `out-of-the-black.stems.json` (kept beside it) | |
| Sections | Count In (2 bars) … END, end to end in 4/4; `OUT OF THE BLACK` is 16.75 bars, so bar 19 is 3/4 | 21 sections, 215.75 bars |
| Cues | one cue list, each cue at a section-relative place; 27 block, 38 don't (the chorus bass in/out, risers, peaks track the cue before); two pairs share a place | 65 |
| Cue recipes | steps on a target (a role, roles together, a part of a role by where it is: `Dimmer`, `Color`, `Split`, `FocusPoint`, `FocusDirection`, `FocusDelta`, `Raw`), effects on a target (some with their own tricks, `Invert: Pan`), profile looks | 342: 282 steps, 54 effects, 6 looks |
| Effects used | fire flicker, ballyhoo, colour fire, can can, lightning, strobe, pair and quarter chase, meteor, paparazzi, dual scanner, strobe burst and riser, gobo shake, head bang, cross, random jump, pan fan, tilt bounce, fly out, random strobe | 21 kinds |
| Fades | 0.5 to 8 s on 11 cues (7 with per-class timing: colour and dimmer snap) | |
| Hits | one-shot triggers (`once`, `Delta` on dimmers and on the tower lamps' rings and blinders), on roles, unions and halves of the stage; generated from the drum stems | 1,197 |
| Markers | kick, snare, crash, tom, stop: the hits' source | 882 |
| Library | the song's: palette `Out Of The Black` (Primary Red, Secondary Deep Amber, Accent Amber, Tertiary Deep Red, White Warm White, White 2 Open White), colours Ember and Molten, the split Embers, 3 looks; the set's `library/jt-recital.json` under it; the profile `ignition.ig-profile` under that | |
| Rig | Room 138 (CBU), the 33-channel mobile rig: 4 towers (24 lamps, each a colour ring and a warm blinder, + whole-tower channels), 4 tower movers, 8 tree pars, 2 Solena wall bars, 4 RockStrips (8 RGB sections each); 88 fixture records | universe 1 |
| Roles bound | Key and Fill (the trees, lit as one colour layer), Wash (the towers whole), Audience (the tower lamps), Back (wall bars), Floor (RockStrips), Bars, Movers | |
| Clock | the recital reference's warp markers: 159 bpm to audio 265.4 s, then 152.1, 157.0, 156.0; the song beat = clip beat + 4; audio 0 s is song beat 7.625 | 324.123 s |

How the old engine made DMX: the old visualizer's playback (`ignition-viz`
`playback.rs`, `tick_playback`) held the cue list as the Song playback;
each frame it pointed the player at the song position (`seek`), advanced the
trigger bus, summed the ringing hits over the cue's output (dimmer HTP within
a class, everything else latest), dropped the cue's colour on a fixture whose
emitters a hit was setting, solved colour intents per fixture and encoded
through the venue's patch (`show.rs` `apply_output`). Effects ran on song
seconds at a constant 159 bpm (the recorder's `secs_of`).

## The goldens

`features/lighting/shared/lighting-data/data/goldens/`: every frame of the
song at 40 Hz from that engine (old Studio at `1dcad370` with `f2941105`),
12,965 frames, 280 KB stored. See its README for the command.

## The translation (`show-import`)

The song is a super scene, in myDMX 5's sense: an **Ignition folder** of
lighting tracks, stacked, each holding scenes as items, and every scene
naming what it plays in the show library, so the song can be relinked to
another library or show and plays that one's scenes of the same names.

| Track (in the Ignition folder) | Its scenes (items) |
|---|---|
| Looks | a scene per cue that names a look |
| A track per target: Movers, Key + Fill (the trees), Wash, Back, Floor, Bars, Audience, and parts and unions (`Movers (x < -2.8)`, the left mover; `Movers + Back`; `Audience (z < 0.56)`) | a scene from each cue that lights the target without tracking, holding the cues that track it: each cue's part is a set clip naming a library scene (`<cue> · <target>`: its colour, aim (a focus point, or a direction, and a nudge), level, a beam preset and the effects riding on it, with their tricks); raw values (a gobo slot, a lamp's warm white) are a beam preset made for them (`raw: …`); a cue's fade is the clip's fade in |
| Hits 1–11 | a scene per section, each hit an effect clip on its own target, the effect an FX palette in the show's library that fires once |

The library: 106 scenes for the 286 set clips (a part played again is the
same scene, changed in one place). Around the folder: the tempo map from the
warp markers (count-in at 159 from beat 0, a 3/4 bar at bar 19), the 21
sections as regions, the venue's patch (lamp by lamp) and the show library.
The cues aren't markers: they're where the scenes start, and the clips are
named after them.

**How the tracks stack:** as one cue stack across every track
(`show_cook::items::folded`). A scene laid down later takes what it
touches, and what it doesn't touch carries on, across tracks as within
one (myDMX: on equal priority, the latest scene wins); scenes one after
another on a track hand over as clips on a lane do; where scenes start
together they're taken as laid down. Dimmers within one priority take the
highest. The hits ring over everything, summed; a hit on a fixture's
emitters (a lamp's ring) is what it shows while it rings.

| | The show | Carried | Not carried |
|---|---|---|---|
| Cues | 65 | 65 (two pairs at one place, a take each) | |
| Recipes | 342 | 342 | |
| Effects | 54 | 54 | |
| Looks | 6 | 6 | |
| Hits | 1,197 | 1,197 | |
| Sections | 21 | 21 (regions) | |
| Per-class fade timing | 7 cues | | a clip crossfades every attribute over one time (colour and dimmer would snap) |
| Drum markers | 882 | | the authoring's input, not lighting (the hits made from them are carried) |

Listed as not carried exactly: cue `· riser`'s order on the movers (an
effect before a step; a palettes clip applies its palettes first).

The session: `fixtures/out-of-the-black.session` (written by
`examples/import_old_song.rs`), the project round-trips through it.

## The proof (show-import's tests, light-frames' tests)

| Comparison | Exact frames |
|---|---|
| The Ignition folder vs the one item it was cut from (every other frame) | 6,483 / 6,483, byte for byte |
| Translated items vs the cue list played on the rewrite (same evaluator maths) | 11,979 / 12,965 (the rest: the carried fades) |
| Translated items (fades carried) vs the golden, up to the first tempo change (audio 265.4 s) | 8,947 / 10,617; 8,918 / 10,271 outside the 42 fade windows |
| After the first tempo change | 891 / 2,348 |

Stated differences, each with its reason:
- **Fades** (11 cues, 0.5–8 s): carried as written; old Studio's recorder never ran a fade (it froze the player at the song's time).
- **After audio 265.4 s:** old Studio held every effect at 159 bpm while the song slowed to 152–157; the new model follows the tempo map.
- **The rest (about 1,350 frames)** is the ported evaluator's, shared by cue list and items: the movers' fine pan bytes (about 680 frames) and single-frame edges where a cue lands (the movers' pan, about 570 frames, matching the cue list exactly on either side).

Safety: the show has a fixture over 3 Hz in 18 stretches (52 s); played through the safety stage (the engine's default), none.

## Watching it

`devenv shell -- scripts/watch-show.sh`: the engine plays the session and sends its DMX as sACN to this machine; `visualizer-3d` shows what arrives (its only input is the wire).
