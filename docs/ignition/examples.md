# Worked examples

Back to [the guide](README.md). Every file named here is in
`features/lighting/ignition/ignition-library/library/` and checked by its
tests.

## (a) DTLA Cinematic Intro: one look, an energy ramp, accent intent hits

**The song.** The top of the show, out of nothing into Drive To LA. Pads to a
black stage (1–28); little glows arrive with the tracks (29); each lead chord
blooms (35, 39, 43, 47); each radio transmission breaks the light up (34, 42,
46, 50); brighter every four bars to the hits (51); a simmer (55–58); pulsing
with the bass (59–65); a dead cut with the beams counting 2-3-4 (66); white
strobes as the band comes in (67) and chaos (68–79); a jitter build into
Drive To LA's still bar 1.

**As programmed in 2026 (before the library):** 417 clips, a lane per tower,
hand-picked effects per section moving glimmer → bump → blast by hand.

**In the system** (`plans/dtla-cinematic-intro.json`):

| Bars | Look | Energy | Focus | Why |
|---|---|---|---|---|
| 1–28 | Black Out (hold) | | | "nothing too much" |
| 29–50 | **Cinematic Hang** | 0.25 → 0.75, a step every 4 bars | dark | Glow → Bloom → Bright: "brighter, brighter and brighter" |
| 51–54 | Cinematic Hang | 1 (Slam), a `blast` on 51.1 | dark | "really bright here. Hits." |
| 55–58 | Cinematic Hang | 0.55 | dark | the simmer |
| 59–65 | Riff Hammer | 0.68, hits pinned to `flash` | dark | "pulsing with the bass" |
| 66 | Black Out, `mover-pop` on the beams at 66.2 | | | "cut, two, three, four" |
| 67–79 | Peak Chaos | 1 → 0.68, a white strobe fill on 67.1 | dark | the band in; "go crazy" |
| 80–82 | Peak Chaos | 0.84, `dtla jitter build` over 12 beats | | the build into Drive To LA |

Preset: **Nights Out** (back Turquoise, accent Magenta, front Cool White, hit
Open White). The hang has no black step: bars 1–28 are the Black Out hold,
and an energy under Glow's 0.2 would fade Glow in from dark. The hang's continuous `glow`/`ember` effects (`dtla glow` is one)
are the "little glows"; as energy rises the look's hit palette moves from
glimmer/radio/bloom (light) to soft and colour bumps (medium) to flash/blast
(heavy) **without anyone choosing**.

**What's left as intent cues** (`cues/dtla-cinematic-intro.json`): four
`chord-*` blooms (`soft`, floor and bars, Accent slot, 3-beat decay), four
`radio-*` break-ups (`ghost`, back and beams, `radio hit`), the track hits at
49 (three stabs, back, Hit slot) and the INST hit cell as one `follow` rule on
the `LX: hit` markers. Eleven cues instead of 417 clips, none naming a tower.

## (b) A template rock song as a plan

`plans/template-rock-song.json`, the shape most songs have:

| Section | Look | Energy | Focus | Timed |
|---|---|---|---|---|
| Intro | Riff Hammer | 0.44 | silhouette | hits pinned to `back-stab` (keep the silhouette) |
| Verse 1 | Groove Drive | 0.28 | lead | preset Cool |
| Pre-Chorus | Groove Drive | 0.44 → 0.92 | all | a 4-beat `riser` build a bar before the end |
| Chorus 1 | Driving Chorus | 0.36 | all | a `hard` hit on 1.1 |
| Verse 2 | Groove Drive | 0.52 | lead | preset Cool |
| Chorus 2 | Driving Chorus | 0.6 | all | a `hard` hit on 1.1 |
| Bridge | Open Space | 0.2 → 0.68 | ambient | a Stop on the bridge's last bar, beat 3 |
| Chorus 3 | Payoff Wash | 0.92 | all | a `max` hit on 1.1 |
| Outro | Ember Fade | 0.84 → 0.2 | silhouette | the Ending with a `final` crash |

**Why it reads well:** energy leaves headroom (chorus 1 at 0.36 of Driving
Chorus, between Chorus at 0.2 and Bigger at 0.6; chorus 3 a different look
at 0.92); every look's first step is at 0.2, so a value under it fades that
step in from dark and `0` is dark; focus changes tell the story
(silhouette intro, the singer in verses, the band in choruses); the colour
changes only where the song does (Cool verses over the Warm song). To use it:
copy, rename sections to the song's regions, set the preset, change only what
this song does differently.

## (c) Out Of The Black: the song layer as intent cues

The song is built on stops: every stop a true blackout, every hit out of it a
white stab, riffs red with light falling down the towers, verses cold blue.
The system layer is a plan of Riff Hammer (red), Intimate Verse with the
"Cold" variant, Driving Chorus, Peak Chaos for the hook, Open Space for the
bridge instrumental. What only this song does is `cues/out-of-the-black.json`:

| Cue | When | What | Why it's a cue |
|---|---|---|---|
| `stabs` | **follow** crash or snare ≥ 0.8, ≥ 1 beat apart, in Intro, Instrumental, Hook, Hits | `stab`, `max`, all roles, Hit slot, half a beat, dimmer out over 0.5 beats, colour snapped | **the 55 white stabs are one rule**: it follows the drummer, so a different take still lands |
| `crash-stabs` | follow crashes ≥ 4 beats apart in the choruses | `stab`, `accent`, back and towers | stabs in the choruses, smaller |
| `stop-107` … `stop-214` | 107.3, 137.2, 204.1, 212.1, 214.1 | `blackout` for n beats | the band's stops |
| `shaft-137` | 137.2 | `cut-except` key on point Vocal, Hit slot | one shaft on the singer through the stop |
| `build-band-in`, `build-dropped`, `build-swell` | 96.1, 141.1, 205.1 | `build` over 32/32/28 beats (`ootb charge`, `riser`) | three builds, each to a bigger reveal |
| `reveal-11` | 11.1 | `hit`, `max`, `ootb reveal` | the first slam out of the black |
| `tower-fall` | follow every beat in the riff sections | `pattern` on towers, `order: top-to-bottom` | gravity: by height, not lamp numbers |
| `converge`, `fan` | follow every 2 bars | `move` beams `outside-in` to `point:Vocal`; `side: mirrored` | the crown and the wings, by side |
| `end-slam` | 213.1 | `hit`, `max`, Back slot | the last red slam |

Per-attribute timing (the dimmer falling over half a beat while the colour
snaps) is expressible here; the old import lost it.

## (d) The same show on two venues

The same cues and plan, resolved by `ignition_library::resolve` against the
example venues (`library/venues/`):

| Role the show names | room138 mobile rig | club rig |
|---|---|---|
| key | Tree Faces | Front Pars |
| back | Tower Lamps, Wall Bars | Back Truss |
| towers (OOTB `tower-fall`) | Tower Lamps | → **back**: Back Truss, ordered by height |
| bars | Wall Bars | → floor (none) → back: Back Truss |
| floor (kick floor effects) | RockStrips | → bars (none) → **key**: Front Pars |
| beams (`converge`, `fan`) | → **movers**: Movers | Moving Heads |
| blinders (`blast` at the top) | → audience (none) → **wash**: Tree Colour, white | Blinders |
| strobe (Peak Chaos's top step) | → **wash**: Tree Colour, capped at 10 Hz | Strobe, capped at 8 Hz |
| house (the Talking overlay) | **unmapped**: a finding (Talking lights the key and audience without it) | House |

What changes between them: only which lamps do each job, and the strobe
ceiling. What a person does per venue: bind its groups to roles once. The
room138 effects (tower falls, climbs, snakes, the clock) read normalised
places, so on the club rig `ootb tower fall` falls down the back truss by
height and a "tower 1" figure plays on its stage-right column.
