# The recital's live actions, and what the defaults should be

Back to [the guide](README.md). This page reads the designer show of JT's
Senior Recital (the Dec 7 programming, 18 songs, 68.8 minutes of sections)
for the six live actions (Hit, Fill, Build, Stop Groove, Stop, Ending), says
what the generic actions in `library/actions/*.json` do, which song
effects were promoted, how much of the show the default library plays
(before and after the fixes made from it), and the proof: two songs rebuilt
from the library alone and rendered beside the designer show. [examples.md](examples.md) and
[layers.md](layers.md) already cover the plan and cue formats; this page
doesn't repeat them.

The analysis scripts are in [`recital/tools/analysis/`](recital/tools/analysis/)
(they read the shows from the owner's machine and write to
`/tmp/recital-analysis/`; the shows were only read). Their result, one
mapping per song, is [`recital/mapping/<song>.json`](recital/mapping/):

| File | What it does |
|---|---|
| `parse.py` | Reads each song's session text (its unmuted designer lighting item: clips, lanes and their targets) and the drum-hit items, and the regions from the songs' sessions; writes `clips.json` |
| `actions.py` | Sorts the clips into the six actions; `catalog.txt` lists every one |
| `sections.py` | One profile per region: levels per role, colours, effects and their share, hits a bar, blackout share |
| `libmeta.py` | Reads the effect library's `kind`, `weight`, `tags`, `song`, alias |
| `mapping.py` | Maps each region to a look, energy, focus and triggers, classifies it, writes `mapping/<song>.json` and `coverage.json` |
| `stats.py`, `doc_tables.py` | The numbers and tables on this page |

## How the show is built

Each song is one lighting item with about 20 lanes, each lane aimed at one
room group. The roles they map to:

| What the show used (lane → group) | Role |
|---|---|
| Faces | key |
| Tree colour | wash |
| Tower lamps, Tower 1–4, Tower fx, Hits, Tower hits | towers (the back) |
| Wall bars, Wall fx, Wall hits | bars |
| Floor strips, Floor fx | floor |
| Movers, Movers fx, Mover hits | beams |
| Back hit (towers + bars + beams) | back + beams |
| Flash (no target) | the whole rig |
| Blackout (no target, level 0) | the whole rig, out |

- **Clips:** 3,942 colour-and-level presets and 764 effect clips. Times are
  beats; fades are beats.
- **Colour:** every clip names a fixed colour (Open White 850, Magenta 532,
  Turquoise 440, Amber 289 …). No clip uses a scheme slot. Each song keeps
  to two or three colours plus white, which is exactly a preset's back,
  accent and hit slots; the library already has a preset per song.
- **Levels:** looks are set by preset level per group (verses 0.2–0.5 on
  the back with the key 0.6–0.85; choruses everything 0.8–1). Effects ride
  the look relative (`rel`), at intensity 1.
- **Drums:** 14 songs carry kick, snare and crash hit items. 63% of all
  hits land within an eighth of a beat of one.

## Per song

| Song | bpm | Hit | Fill | Build | Stop | Stop Groove / ring | Ending |
|---|---|---|---|---|---|---|---|
| Seven Nation Army | 120 | 38: back+beams ×31, all ×7; Open White; ½ beat, decay 0.35 | `ootb tower fall` 4b ×3, `ootb floor split` 8b ×3 | - | 2 × black: 2.5b, 5.5b | - | two white crashes |
| Berenstein | 135 | 9: all; Open White ×8, Turquoise; ½ beat, decay 0.25 | - | - | - | - | embers fade, 8b |
| Better Strangers | 140 | 12: back+beams ×8, all ×4; Cyan; ½ beat, decay 0.4 | `ootb converge` 8b ×4, `ootb tower fall` 4b | `ootb tower climb` 8b ×4 | - | Break: 2 bars of wash at 0.25, no effects | Cyan crash, black 6b |
| DTLA Cinematic Intro | 160 | 28: all ×24, beams ×3; Open White; ½ beat, cut (no decay); fx `dtla radio` ×8, `dtla strobe` ×5 | - | `dtla jitter build` 12b | 2 × black: 112b (the dark open), 4b | - | segues into Drive To LA |
| Drive To LA | 160 | 29: all ×20, towers ×8; Open White, Magenta; ½ beat, cut; fx `drive tilt drop` | `drive clap pulse` 8b ×2, `drive synth walker` 8b | `drive tilt down` 32b | 1 × black 1b; the outro chopped by blacks | KEYS ONLY: bars at 0.1, still | white crash, black 4b |
| Figure It Out | 108 | 6: back+beams ×3, all ×3; Open White; ½ beat, decay 0.4 | `ootb converge` 8b, `ootb tower fall` 4b | - | 1 × black 2b | - | white hit, black 6b |
| Fire | 120 | 66: all ×34, towers ×32; Gold, Amber, Open White; ½ beat, decay 0.4; 27 below full | `fire flames` 8b ×2, `fire kick floor` 8b ×2 | `fire rise` 8b ×2 | 9 × black: 4b ×3, 1b ×2 …; 7 back on a flash | 10 ringing downbeat flashes (1b, decay 0.8) | `fire dying` 17b |
| For You | 105 | 2: all; Gold, Open White; 1–1.5b, decay 0.75–1 | - | `fy strobe build` 8b (all roles) | 1 × black 1b, back on a flash | 2 ringing flashes | embers fade, 8b |
| Heart Isn't Ready | 107 | 11: all; Open White; ½ beat, decay 0.25 | `hir clock` 4b | `hir eighth build` 16b (all roles) | 3 × black 1b, each back on a flash | Breaks: 1 bar near dark | embers fade, 12b |
| Hey! | 87 | 11: all; Open White, Gold; ½ beat, decay 0.25; fx `hey verse hits` ×20, `hey tag fall` ×2 | `hey kalimba` 8b ×3, `hey tag fall` 5b | - | 3 × black 2b | - | white crash |
| Know Me | 127 | 63: towers ×58, all ×5; Lavender, Open White; ½ beat, decay 0.4; 45 below full (velocity) | `knowme kick floor` 8b ×2, `ootb fan` 8b | `knowme rise` 8b ×2, 16b | 1 × black 2b | 5 ringing downbeat flashes | `knowme fade` 12b |
| No One Knows | 167 | 132: towers ×102, bars ×14; Open White, Gold; ½ beat, cut; 77 below full; fx `drive tilt drop` ×8, `sa explode` ×3 | - | `dtla jitter build` 16b ×3, 8b ×2 | 2 × black 8b (the hits) | - | white crash, black 4b |
| Not Too Much Longer | 117 | 31: towers ×24, all ×7; Ice, Open White; ½ beat, decay 0.4; 24 below full | `ntml kick floor` 8b ×2 | `ntml rise` 8b ×2, 16b | - | 7 ringing downbeat flashes | `ntml ring out` 18b |
| Out Of The Black | 159 | 55: all; Open White; ½ beat, cut | `ootb fan` 8b, `ootb tower fall` 8b | `ootb tower climb` 48b, 16b | 8 × black: 32b ×3 (stab sections), 1b ×2, 16b; 6 back on a flash | - | white crash, black 12b |
| Sad But True | 93 | 32: all; Open White; 0.4b, decay 0.3; fx `sbt strobe` ×2 | - | `ootb tower climb` 40b | 2 × black 3b, 4.4b | - | white crash, black 7b |
| She's American | 116 | 85: bars ×49, all ×18; Open White, Magenta; ½ beat, cut; fx `sa explode` ×6 | `sa staccato` 8b ×6 | `sa tempo chase` 12b | 4 × black 4b, 3 back on a flash | - | white crash, black 12b |
| Sleeptalker | 122 | 48: back+beams ×42, all ×6; Red at 0.45–0.6, Open White; ½ beat, decay 0.4 | `ootb tower fall` 4b ×2, `ootb converge` 8b | `ootb tower climb` 16b ×3 | - | - | white crash |
| WORST PART OF YOU | 183 | 78: all ×36, bars ×30; Open White; ½ beat, decay 0.4; 41 below full | `ootb fan` 8b | `wpoy eighths` 8b ×3, 32b | 1 × black 4b; the outro chopped by 1-beat blacks | 6 ringing downbeat flashes | `wpoy blinding` 8b (white, held) |

`ootb tower fall` and `ootb fan` are the accents left after they were cut
back from a constant bed: the fall is the last bar of a turnaround or
chorus (a fill), the fan opens a chorus for two bars (a downbeat hit on the
beams).

## Across the songs, per action

| Action | What the show does (counts over 18 songs) |
|---|---|
| **Hit** | 736 hits in all 18 songs. Length ½ beat (615), 1 beat (46). Two shapes: a **stab** cut dead at ½ beat (383, the hard rock songs) and a **fall** of 0.25–0.4 beats (323). 71% white, the rest the song's accent colour (Gold, Lavender, Ice, Cyan, Red, Magenta). On the whole rig (292), the towers (249), the bars (93), back + beams (84). 35% below full, following the drum's velocity (0.77–1) or a set lower level (0.45–0.6 for a backbeat). 63% on a drum hit (snare 300, kick 272, crash 85); 30% off the beat (chart figures). 14% on a section's first beat. 30 **ringing** hits: 1 beat, decay 0.8, on a section downbeat. |
| **Fill** | 48 fills in 13 songs, 8 beats (39) or 4 (8), ending on the next section. A fall down the towers for a bar (9, plus 5 more inside sections), the beams converging (6), a floor split or kick floor (7), a stutter or strobe for solos and band-ins (`hey stutter`, `fire wobble`, `bs strobe`, `figure strobe`, `dtla strobe`). |
| **Build** | 37 builds in 12 songs, 8 beats (19) or 16 (13), rarely 32–48. A staircase climbing the towers (11), a strobe or eighth-note riser on every role (17: `dtla jitter build`, `fy strobe build`, `hir eighth build`, `wpoy eighths`), the beams rising (8). |
| **Stop** | 40 stops in 14 songs, always the whole rig to **black** (a level-0 lane over everything), 1–4 beats (25), on beat 1 (17), 3 (12) or 4 (8). 24 come back on a white flash on the downbeat; 24 restart their effects there. Long blacks (16–32 beats) are stab sections, not stops. |
| **Stop Groove** | No freeze in the show: the chord-ring moments are breaks of 1–2 bars with every effect off and the stage held low (Better Strangers' wash at 0.25, Heart Isn't Ready near dark, Drive To LA's KEYS ONLY at 0.1), and the 30 ringing hits (1 beat, decay 0.8). |
| **Ending** | Two families. **Ring out** (6 songs): the look fading over 8–18 beats, every role, low lamps last (`ntml ring out` 18, `fire dying` 17, `knowme fade` 12, embers fading 8–12). **Crash to black** (10 songs): a ½-beat white crash on the last hit, then black, often after the outro is chopped into 1-beat blacks. WPOY holds a white-out 8 beats. |

## Derived generic actions

What `library/actions/*.json` should hold, from the counts above. Energy
bands overlap as the current files do; names are existing library effects.

| Action | Band (energy, weight) | Effects | Tags (`any`) | Roles |
|---|---|---|---|---|
| Hit | 0–0.4, light | `soft bump`, `colour bump` | `soft-bump`, `colour-bump`, `glimmer` | towers/back, accent slot, at 0.5 |
| Hit | 0.36–0.72, medium | `back stab`, `mover pop`, `colour bump` | `back-stab`, `mover-pop`, `colour-bump` | back + beams, hit slot |
| Hit | 0.68–1, heavy | `flash`, `stab`, `blast` (`blast` on a section's first beat) | `flash`, `stab`, `blast` | all, hit slot |
| Fill | 0–0.45, medium | `ootb converge`, `meteor` | `converge`, `comet`, `meteor` | beams, bars |
| Fill | 0.4–0.75, heavy | `ootb tower fall` (→ `beat fall`), `chase eighths` | `fall`, `chase`, `eighths` | towers/back |
| Fill | 0.7–1, heavy | `stutter`, `strobe chase` | `stutter`, `strobe` | all |
| Build | 0–0.45, medium | `beam rise`, `ootb tower climb` (→ `staircase`) | `riser`, `climb` | beams, towers |
| Build | 0.4–0.75, heavy | `rig build`, `surge` | `riser`, `fill-up`, `eighths` | all |
| Build | 0.7–1, heavy | `strobe riser`, `dtla jitter build` | `strobe`, `riser` | all |
| Stop Groove | – | none: freeze, ring down | – | all |
| Stop | 0–1, heavy | `hit stop` | `hit-stop`, `cut` | all |
| Ending | 0–0.55, light | `ring out`, `dissolve` | `ring-out`, `fade` | all |
| Ending | 0.5–1, heavy | `white out`; crash `flash`, `blast` | `final`, `blast` | all |

| Action | Timing | Today | Why |
|---|---|---|---|
| Hit | `decay_beats` 0.5 | 1 | 84% of the show's hits last ½ beat, falling over 0 to 0.4 beats; a section downbeat may ring 1 beat |
| Fill | `length_bars` 1 | 1 | keep: falls are 1 bar; the beam moves (converge, fan) run 2 |
| Build | `length_bars` 2 | 4 | 19 of 37 builds are 2 bars, 13 are 4 |
| Stop Groove | `ring_beats` 2, add `settle` 0.25 | 2 | breaks hold the stage at about a quarter with effects off |
| Stop | `settle` 0 | 0.25 | all 40 stops are black; `hit stop` already leaves the top rows at 0.2 as the accent |
| Ending | `ring_beats` 12 | 4 | ring-outs run 8–18 beats; the heavy band is crash then black, its own `white out` decay doing the ring |

**Changes to the six files and to `hit-stop.luau`:**

1. `hit.json`: `decay_beats` 1 → 0.5; medium band add `mover-pop`; heavy
   band add `stab`. Say in `about` that the hit follows the drummer's
   snare and kick where the session has drum hits (63% of the show's do)
   and scales with velocity.
2. `fill.json`: add `fall` and `converge` to the bands (the show's two
   most used fills); heavy band add `stutter`.
3. `build.json`: `length_bars` 4 → 2; low band add `climb` and `beam rise`;
   heavy band add `dtla jitter build` (the show's own strobe riser, five
   uses in two songs).
4. `stop.json`: `settle` 0.25 → 0. A released Stop should fire one heavy
   Hit on the downbeat it ends on (24 of 40 stops come back on a white
   flash).
5. `stop-groove.json`: add `settle` 0.25 (the stage after the ring), keep
   `ring_beats` 2.
6. `ending.json`: `ring_beats` 4 → 12; light names `ring out` first (it is
   the recital's ring out, used by Know Me, Not Too Much Longer and as
   Fire's `fire dying`); heavy crash `flash` before `blast` (all 29 final
   crashes are a ½-beat white flash).
7. `hit-stop.luau`: keep. Its `accent` 0.2 on the top rows is the only
   light in a stop; 0 should be allowed (it is: `min = 0`).

**A finding in the looks:** every look's `fill` palette asks for the tag
`fill`, and no effect carries it (the fill effects say `kind = "fill"` and
tags like `stutter`, `strobe`, `chase`). Either give the fill effects the
`fill` tag or have the looks' fill bands name `fall`, `chase`, `stutter`,
`strobe`, `converge`.

## Coverage: the show from the default library

**The bar:** about 95% of the show by time played with only the library's
looks, the six actions, energy and focus; only signature moments stay song
intent cues.

**Method** (`mapping.py`):

- **Look** per region by rules over the lit roles, the effects' tag
  families (drums, pulse, glow, wave, riff, chaos, fire, bass, beams) and
  the region's name: black ≥ 60% → Black Out; fire → Firelight; chaos on
  the back → Peak Chaos; riff on the back → Riff Hammer; turnarounds and
  tags → Riff Hammer; down choruses and outros below half → Ember Fade;
  waves → Tide; choruses → Driving Chorus (the last one Payoff Wash);
  bridges with the beams up and the key down → Open Space; drums or pulses
  → Groove Drive (key on) or Dramatic Silhouette (key off); then Cinematic
  Hang, Intimate Verse, Still Picture.
- **Energy** 0.2 + 0.8 × the mean level of towers, bars, floor, wash and
  beams, +0.1 where hits run at one a bar or more. **Focus** from the key:
  under 0.2 silhouette (back lit) or dark; under 0.5 ambient; lit with the
  back under 0.45 lead; else all.
- **Triggers** at `bar.beat` from the clips: hits (with the drum they land
  on and their decay), fills, builds, stops (with `release_hit` where the
  show came back on a flash), Stop Groove on breaks with effects off, one
  Ending per song.
- **Class** per region: **covered** when today's look plays every effect
  that runs over 40% of the region (its continuous tag family on that
  role; the towers play as the back, the movers as the beams; anything of
  kind build, fill, hit or ending is a trigger); **gap-fix** when only the
  fixes below make it so; **song-specific** when a signature effect runs
  over 40% of it or it is a signature moment.

The class is strict about the continuous layer: a chorus whose look is
right but lacks the kick on the floor counts as a gap. Levels and colour
are covered everywhere (look steps and the song's preset).

| Song | Minutes | Covered before | Covered now | Song-specific | What stays song-specific |
|---|---|---|---|---|---|
| 7-nation-army | 3.7 | 21% | 100% | 0% | — |
| berenstein | 4.2 | 49% | 100% | 0% | — |
| better-strangers | 4.1 | 20% | 100% | 0% | — |
| cinematic-intro | 2.0 | 61% | 61% | 39% | DTLA's chord blooms and radio break-ups; DTLA's track hits |
| drive-to-la | 3.3 | 60% | 85% | 15% | Drive To LA's break claps; Drive To LA's bridge claps; Drive To LA's synth walker tag |
| figure-it-out | 3.1 | 73% | 100% | 0% | — |
| fire | 3.4 | 21% | 100% | 0% | — |
| for-you | 3.1 | 10% | 100% | 0% | — |
| heart-isnt-ready | 3.3 | 20% | 100% | 0% | — |
| hey | 4.1 | 23% | 96% | 4% | Hey!'s tag figure |
| know-me | 5.0 | 21% | 100% | 0% | — |
| no-one-knows | 4.2 | 61% | 82% | 18% | No One Knows' riff figure: tower hits by chart, velocity-scaled |
| not-too-much-longer | 4.3 | 16% | 100% | 0% | — |
| out-of-the-black | 5.4 | 28% | 91% | 9% | OOTB's stab section: white stabs on every crash/snare out of black; OOTB's swell into the last red slam |
| sad-but-true | 5.3 | 14% | 100% | 0% | — |
| shes-american | 4.3 | 84% | 100% | 0% | — |
| sleeptalker | 3.1 | 33% | 87% | 13% | Sleeptalker's outro in threes |
| worst-part-of-you | 2.8 | 57% | 94% | 6% | WPOY's strobe hits by chart (30 in 8 bars) |
| **All 18** | **68.8** | **35.7%** | **95.3%** | **4.7%** | |

### The gap fixes, ranked by show time they cover

| # | Fix | Minutes | Concretely |
|---|---|---|---|
| 1 | **New look: Tide** | 12.5 | A wave rolling across and up the back (promote `tide`, below), sparkle on the bars (`snare sparkle`), kick floor, beams drifting. Steps: Swell 0.2 {back 0.6, bars 0.3, wash 0.25, key 0.4}; Tide 0.6 {back 1, bars 0.8, floor 0.8, wash 0.4, key 0.85, beams 0.5}; Flood 1 {back 1, bars 1, floor 1, wash 0.9, key 1, beams 1}. Default preset `sea`. Hits: towers, accent slot, by velocity. Plays Know Me, Not Too Much Longer, For You, Heart Isn't Ready and bridges in Berenstein, Hey!, She's American |
| 2 | **Bass swell on the bars** | 7.3 | Add a continuous `{tags: [bass, breathe], roles: [bars]}` from the first step to Dramatic Silhouette, Riff Hammer and Open Space (promote `bass swell`) |
| 3 | **Kick floor wherever the floor is lit** | 7.5 | Add `{tags: [drums, kick, floor], roles: [floor]}` to Driving Chorus, Payoff Wash, Riff Hammer, Peak Chaos, Dramatic Silhouette and Open Space; Groove Drive's floor also takes `centre-out` |
| 4 | **Snare on the towers in the big looks** | 6.5 | Add `{tags: [drums, snare], roles: [towers]}` to Driving Chorus, Payoff Wash, Peak Chaos, Riff Hammer, Open Space (the back keeps its pulse) |
| 5 | **Glints on the towers** | 6.4 | Add `{tags: [glint, sparkle], roles: [towers]}` from the middle step to Driving Chorus, Payoff Wash, Open Space, Groove Drive, Dramatic Silhouette, Peak Chaos |
| 6 | **Groove Drive's bar tick** | 4.2 | Its roles say "bars: Accent slot, ticking", its continuous has nothing on the bars: add `{tags: [pulse, bars], roles: [bars]}` from Push |
| 7 | **Payoff Wash keeps the chorus's pulses** | 2.9 | Add the floor's `centre-out` and a `pulse` on the towers |
| 8 | **New look: Firelight** | 2.7 | Flames on the back (promote `flame lick`), embers on the bars and floor, kick floor; default preset `fire`; for burning, warm rock sections |
| 9 | **A pulse on the back in Dramatic Silhouette** | 2.3 | Add `{tags: [pulse, beat], roles: [back]}` from Drive (quarters and stomps under a silhouette) |
| 10 | **Beams drifting in the dark looks** | 1.7 | Add `{tags: [beams, drift], roles: [beams]}` to Dramatic Silhouette, Riff Hammer, Cinematic Hang, Ember Fade |
| 11 | **Lightning in Dramatic Silhouette** | 1.0 | Its `include` names `lightning`; add `{tags: [lightning, storm], roles: [back]}` from Drive |

Plus the action changes above and the `fill` tag finding: without them the
show's fills, builds and stops play, but as different effects and timings.

### What stays song-specific (4.7%)

| Song | Moment | Minutes |
|---|---|---|
| No One Knows | the turnaround riff: tower hits by chart, velocity-scaled (81 hits) | 0.7 |
| DTLA Cinematic Intro | the chord blooms, radio break-ups and track hits | 0.8 |
| Drive To LA | the break and bridge claps, the synth-walker tag | 0.5 |
| Out Of The Black | the stab section out of black; the swell into the last red slam | 0.5 |
| Sleeptalker | the outro in threes | 0.4 |
| WORST PART OF YOU | 30 strobe hits by chart in pre-chorus 2 | 0.2 |
| Hey! | the tag figure (and the verse figure on the towers, inside its verses) | 0.15 |

Each is an intent cue built from library pieces ([layers.md](layers.md)).

### Section → look per song

† gap-fix, ‡ song-specific; energy then focus. The full mapping with
triggers is [`recital/mapping/<song>.json`](recital/mapping/).

| Song | Sections → look (energy, focus) |
|---|---|
| Seven Nation Army | 7 Nation Army riff-hammer 0.45 silhouette; Verse 1 riff-hammer 0.45 silhouette †; Turnaround riff-hammer 1 silhouette; Chorus driving-chorus 0.95 silhouette †; Turnaround riff-hammer 1; Intro riff-hammer 0.45; Verse 2 riff-hammer 0.45 †; Turnaround riff-hammer 1; Chorus payoff-wash 0.95 †; Bridge open-space 0.55 †; Turnaround riff-hammer 1; Epic Vocal Solo dramatic-silhouette 0.95 †; END dramatic-silhouette 0.9 (all silhouette: the song has no key) |
| Berenstein | Intro cinematic-hang 0.5 ambient; Band In driving-chorus 0.95 all †; Verse 1 groove-drive 0.75 all; Chorus driving-chorus 0.95 all; Instrumental tide 1 all †; Verse 2 groove-drive 0.75 all †; Chorus 2 driving-chorus 0.95 all †; BRIDGE tide 0.6 all †; BRIDGE driving-chorus 0.85 all; Refrain driving-chorus 1 all; Chorus 3 payoff-wash 0.95 all †; Down Chorus ember-fade 0.45 lead; END ember-fade 0.3 lead |
| Better Strangers | Intro, Verses, Instrumentals dramatic-silhouette 0.7–0.95 †; Turnarounds riff-hammer 0.65 †; Choruses driving-chorus 0.95 †, the last payoff-wash †; Break still-picture 0.35 dark; GTR Solo driving-chorus 0.85 all; Bridge open-space 0.65 †; Tags dramatic-silhouette 0.5; Outro dramatic-silhouette 0.85 †; END black-out (all silhouette: no key) |
| DTLA Cinematic Intro | Intro black-out; Chords dramatic-silhouette 0.55 ‡; Hits dramatic-silhouette 0.7 ‡; Band In driving-chorus 0.8 ambient |
| Drive To LA | Intro dramatic-silhouette 0.65; Verse 1 intimate-verse 0.4 lead; PreChorus intimate-verse 0.6 all; DownChorus ember-fade 0.35 †; Chorus driving-chorus 0.5 lead; Interlude groove-drive 0.8 all †; Break ‡; Verse 2 ‡; PreChorus 2 intimate-verse 0.35 lead; Chorus 2 driving-chorus 0.8 all; Tag still-picture 0.45; Interlude groove-drive 0.8 †; Bridge ‡; KEYS ONLY cinematic-hang 0.2 dark; Chorus 3 driving-chorus 0.8 all; Tag ‡; Outro groove-drive 0.8 all †; END black-out |
| Figure It Out | Intro dramatic-silhouette 0.3; Verse 1 ‡; Drums In groove-drive 0.8 all; PreChorus intimate-verse 0.55 lead; Chorus riff-hammer 0.95 all; Instrumental ‡; Verse 2 groove-drive 0.8 all; Chorus riff-hammer 0.95 all; Turn Around still-picture 0.4 ambient; Guitar Solo groove-drive 0.55 †; Band IN driving-chorus 1 all; END ember-fade 0.55 |
| Fire | Intro, Verses, PreChoruses, Chorus 2–4, Bridges firelight 0.7–1 all †; Chorus driving-chorus 0.55 silhouette; Guitar Solo cinematic-hang 0.5 ambient; END driving-chorus 1 (with the ending) |
| For You | Verse 1 tide 0.4 lead †; PreChorus tide 0.6 †; Chorus 1 tide 0.9 †; Verse 2 intimate-verse 0.45 lead; PreChorus tide 0.6 †; Chorus 2 tide 0.95 †; Bridge tide 1 †; Outro ember-fade 0.5 silhouette † |
| Heart Isn't Ready | Verse 1 tide 0.6 ambient †; Chorus 1 driving-chorus 0.5 silhouette; Break black-out; Verse 2 tide 0.7 ambient †; Chorus 2 tide 0.95 †; Break still-picture 0.2 dark; Build driving-chorus 0.85; Guitar Solo tide 0.95 †; Chorus 3 payoff-wash 0.95 †; END ember-fade 0.45 |
| Hey! | Intro dramatic-silhouette 0.3 ambient †; Verses groove-drive 0.45–0.7 †; Breaks dramatic-silhouette 0.25–0.4 †; Tags still-picture ‡; Choruses driving-chorus 0.95 all; Instrumental tide 1 †; Double Chorus driving-chorus 0.8 †; END driving-chorus 0.95 |
| Know Me | Intro tide 0.5 ambient †; Verses, PreChoruses, Choruses, Build, Outro tide 0.75–1 all †; Guitar Solo dramatic-silhouette 0.55; DownChorus ember-fade 0.55 |
| No One Knows | Hits black-out; Intro dramatic-silhouette 0.65 ambient †; Verses intimate-verse 0.45–0.5 lead; Turnarounds riff-hammer 0.8 ‡; Tags riff-hammer 0.8 †; Choruses driving-chorus 0.8 all; Instrumental groove-drive 0.7 †; Bass dramatic-silhouette 0.35–0.4 †; Guitar Solo driving-chorus 0.85; END black-out |
| Not Too Much Longer | Intro tide 0.5 ambient †; Verses tide 0.65–0.8 †; Choruses tide 1 †; Interludes groove-drive 1 (2: open-space 0.8 †) |
| Out Of The Black | Intro groove-drive 0.75 ambient †; Verse 1 riff-hammer 0.65 †; Choruses driving-chorus 0.95 †, the last payoff-wash 1 †; Instrumental, Hook black-out (stabs as hits); Verse 2 groove-drive 0.65; Interludes riff-hammer 0.6, intimate-verse 0.65; Band In driving-chorus 0.85; Bridges open-space 0.5–0.65 †; Breakdown - Dropped ember-fade 0.45; Breakdown - FULL driving-chorus 1 †; Hook driving-chorus 0.9 †; Hits ‡; Breakdown groove-drive 0.95 †; SWELL ‡; END black-out |
| Sad But True | Intro cinematic-hang 0.45 silhouette; Instrumentals dramatic-silhouette 0.6 silhouette †; Verses riff-hammer 0.8 all †; Choruses driving-chorus 0.95 †, the last payoff-wash †; BREAK black-out; GTR Solo riff-hammer 0.9 †; Bridge driving-chorus 0.9 †; OUTRO driving-chorus 0.95 † |
| She's American | Intro groove-drive 0.85 †; Verses intimate-verse 0.4 lead; PreChoruses intimate-verse 0.75 all; Choruses driving-chorus 0.85–0.95 all; Turnaround riff-hammer 0.65 †; Bridge tide 0.6 †; Instrumental dramatic-silhouette 0.65; END ember-fade 0.35 |
| Sleeptalker | Intro dramatic-silhouette 0.65 †; Instrumentals dramatic-silhouette 0.5; Verses riff-hammer 0.55–0.65 lead †; Choruses driving-chorus 0.9, the last payoff-wash †; Interlude open-space 0.7 †; DownChorus ember-fade 0.45 silhouette; Outro ‡; END dramatic-silhouette 0.95 |
| WORST PART OF YOU | Intro peak-chaos 1 all; Verses, PreChorus intimate-verse 0.45–0.65 lead; Choruses driving-chorus 0.8–1 †; Instrumental, Outro peak-chaos 0.7 silhouette; PreChorus 2 ‡; Bridge 1 intimate-verse 0.6 lead; Bridges 2–3 driving-chorus 1; END driving-chorus 1 |

## Promote to the library

Song effects worth a portable, function-named library effect. Each stays
an alias under its song name (`use("<name>")({ alias = …, song = … })`) so
the sessions keep playing. Ranked by show time they would serve.

| # | Name | What it does | Kind, weight, tags | From | Generic equivalent today |
|---|---|---|---|---|---|
| 1 | `tide` | a soft wave rolling across the back and up it, one swell every few bars, the crest lifting on the kick; can start flat and deepen | continuous, light, `wave`, `towers`, `kick` | `ntml tide`, `knowme wave` (same shape, `grow` param), `hir diagonal`, `fy snake` | none: `wave` and `offset breathe` are recipes on the wash, not a wave by place |
| 2 | `bass swell` | the back breathing with the low end from a floor, by the audio's low band when there is audio, else a swell on each downbeat | continuous, light, `bass`, `breathe`, `back` | `ootb bass swell` (6 songs, on the bars) | none (already portable: rename and alias) |
| 3 | `beat fall` | a band falling from the top of the back to the bottom on every beat, dark around it | continuous, heavy, `fall`, `riff`, `beat` | `ootb tower fall` (fills in 8 songs), `nok fall` (riff tag) | none: merge the two (`depth` and `width` params) |
| 4 | `staircase` | a band climbing each column, each a step behind the one beside it, a staircase every two bars | continuous (or build), medium, `climb`, `riser`, `staircase` | `ootb tower climb` (11 builds in 5 songs) | `wall snake climb` is a matrix chase, not by height |
| 5 | `flame lick` | each column a flame licking up and down at its own rate, guttering at the top, breathing on the half bar | continuous, medium, `fire`, `flicker` | `fire flames` | `fire flicker` flickers the wash, not by height |
| 6 | `beam converge` | the beams flung out to their side on the downbeat and pulled back to their aim over three beats, every two bars | move, medium, `beams`, `converge`, `lead` | `ootb converge` (fills in 4 songs) | none (`pan fan` opens, never closes) |
| 7 | `centre split` | the floor splitting from the centre to both sides on every beat, hard front, soft tail | continuous, medium, `floor`, `centre-out`, `beat` | `ootb floor split` (choruses in 7 songs) | `mirror chase out` chases, without the beat's hard front |

How to write them portable (the shape every library frame effect has):

```luau
-- tide: a wave across the back (by side) and up it (by height)
return {
	family = "intensity",
	about = "a soft wave rolling across the back and up it, the crest lifting on the kick — verses and choruses that flow",
	kind = "continuous",
	weight = "light",
	tags = { "wave", "towers", "kick" },
	params = {
		bars = { default = 2, min = 0.25, max = 8 },
		depth = { default = 0.6, min = 0, max = 1 },
		grow = { default = 0, min = 0, max = 128 },
	},
	frame = function(ctx, f, p)
		local depth = p.depth
		if p.grow > 0 then depth = depth * math.clamp(ctx.beats / p.grow, 0, 1) end
		local phase = ctx.beats / (4 * p.bars) - 0.8 * f.height - 0.5 * (f.side + 1)
		local wave = (0.5 + 0.5 * math.sin(2 * math.pi * phase)) ^ 1.5
		local kick = ctx.hits and ctx.hits.kick
		local lift = type(kick) == "table" and (kick.level or 0) or 0
		local level = math.clamp((1 - depth) + depth * wave + 0.25 * lift * wave, 0, 1)
		return { Dimmer = { rel = level - 1 } }
	end,
}
```

- `beat fall`: `front = 1 - ctx.beat_phase`; lit where `f.height` is near
  `front` (`math.clamp(1 - math.abs(f.height - front) / p.width, 0, 1)`);
  return `{ Dimmer = { rel = -p.depth * (1 - lit) } }`.
- `staircase`: `t = (ctx.beats / (4 * p.bars) - (f.side + 1) / 4) % 1`;
  lit where `f.height` is near `t` (wrapping); same return.
- `flame lick`: a seed per `f.column`; flame height `p.height * (0.55 + 0.3
  * breathe)` with `breathe` from `ctx.bar_phase` on the half bar, plus
  three sines on `ctx.secs`; lit below the flame's tip by `f.height`.
- `bass swell`: `low = (1 - ctx.bar_phase) ^ 2` without audio; `{ Dimmer =
  { rel = math.clamp(p.floor + low, 0, 1) - 1 } }`.
- `beam converge`: `open` from `ctx.beats % 8` over three beats, the side
  from `f.side`; `{ Pan = { rel = side * p.spread * open }, Tilt = { rel
  = -10 * open } }`.

Not worth promoting: `bs hits`, `bs any`, `bs kick` (already aliases of
`drum follow`), the kick floors, snare cracks, rises, stutters and ring-outs
(already aliases of `kick floor`, `snare crack`, `beam rise`, `stutter`,
`ring out`), `knowme sparkle`/`ntml foam` (`snare sparkle`), and the
signature figures listed above.

## What was built from this

The fixes above are in the factory library (library version 2026.12.10.2):

| Fix | Done as |
|---|---|
| New look Tide | `looks/tide.json`: Swell · Tide · Flood, `tide` on the back and towers, `bar sparkle` on the bars, `kick floor` from Tide, `beam drift`, preset `sea` |
| New look Firelight | `looks/firelight.json`: Embers · Burn · Blaze, `fire flicker` on the back and towers, sparkle on the bars, `kick floor`, preset `fire` |
| Kick floor | Driving Chorus (its floor's centre-out became the kick), Payoff Wash, Peak Chaos; Riff Hammer's floor keeps its bass pump |
| Bass swell | Riff Hammer and Dramatic Silhouette's bars (promoted `bass swell`); Open Space has no bars lit, so none |
| Snare on the towers | Driving Chorus and Payoff Wash (`snare crack`); Riff Hammer, Peak Chaos and Open Space already run an effect there |
| Glints | on the **bars** of Driving Chorus (from Bigger) and Payoff Wash (from Full): their towers take the snare, one effect a group (promoted `glint`) |
| Groove Drive's bar tick | `bar tick` on the bars from Push |
| Payoff Wash's pulses | the floor's kick and the towers' snare above |
| A pulse on the back | Dramatic Silhouette from Embers (the snare from Drive, lightning from Slam: the run listed first wins on a group) |
| Beams drifting | Riff Hammer, Dramatic Silhouette, Cinematic Hang (promoted `beam drift`); Ember Fade lights no beams |
| Lightning | Dramatic Silhouette's back from Slam |
| Call and response | promoted `call response` (kind fill, the two sides answering every two bars): Figure It Out's verse and instrumental, held as a Fill, were song-specific in the first pass and are covered now |

**Promoted effects** (portable, roles and places only): `tide` (from `ntml
tide`, `knowme wave`), `bass swell` (`ootb bass swell`), `beat fall` (`ootb
tower fall`, `nok fall`), `staircase` (`ootb tower climb`), `glint` (`hey
glint`, `ootb sparkle`), `beam drift` (`fy drift`), `call response` (`figure
call`, which read room metres). The song effects stay as they are, so the
recital plays unchanged.

**Where the actions differ from the recommendations above:**

- No generic action names a song's effect (`ootb converge`, `dtla jitter
  build`): the named lists use library effects only.
- **Stop's settle stays 0.25.** The rendered show disagrees with "every stop
  goes to black": Out Of The Black's stop stretches sit at about 30% of the
  song's level between full flashes. The release flash is the busker's next
  Hit.
- **The `fill` tag finding is not a gap**: an effect's `kind` is one of its
  selectable tags (`list_effect_files`), so a band asking for `fill` finds
  every fill.
- Hits follow drums and velocity: not done (a hit is a press; a look's
  continuous `drums` effects follow the kit).

**Coverage, measured**: the classes in `recital/mapping/` give **95.3%** of
the 68.8 minutes covered by the factory library (35.7% before), 4.7%
song-specific; `the_recital_maps_onto_the_factory_library`
(`cargo test -p ignition-library`) holds it at 95% or more and every mapped
look to a factory look. The class is the analysis's rule (the look plays
every effect that runs over 40% of a section, or the fix that makes it so),
not a render.

## Proof: two songs rebuilt from the library alone

Out Of The Black (the hardest: signature moments) and Seven Nation Army (a
simple riff song), rebuilt with only factory looks, the generic actions,
energy and focus, and Out Of The Black's two signature stretches as they
are:

- [`recital/rebuilt/out-of-the-black.plan.json`](recital/rebuilt/out-of-the-black.plan.json),
  [`recital/rebuilt/seven-nation-army.plan.json`](recital/rebuilt/seven-nation-army.plan.json):
  plans (`plans/` format, sections by bars) made from the mappings by
  [`recital/tools/to_plan.py`](recital/tools/to_plan.py). It fits each
  section's energy to the look (the energy at which the look's levels on the
  roles the show lit match the show's, towers as the back and movers as the
  beams), and plays a stop's stretch as the look before it at 0.25.
- Rendered on Room 138 at the song's tempo by `cargo run -p ignition-engine
  --example render_plan -- <plan> - <bpm> 4 <seconds> <out.bin>`
  (`ignition_engine::library`: library looks seeded onto the desk, presets
  into the `Live` scheme, the plan played on its clock), beside the designer
  show dumped offline by the engine (reference mode), compared by
  [`recital/tools/compare.py`](recital/tools/compare.py) per second.

| Song | Tempo | Intensity correlation | Lit-channel overlap | Lit/dark agree | Level, rebuilt / original |
|---|---|---|---|---|---|
| Out Of The Black | 159 | 0.61 | 0.66 | 99% | 1.43 |
| Seven Nation Army | 120 | 0.43 | 0.42 | 96% | 1.64 |

Per-10-second rows: [`out-of-the-black.compare.txt`](recital/rebuilt/out-of-the-black.compare.txt),
[`seven-nation-army.compare.txt`](recital/rebuilt/seven-nation-army.compare.txt).

**How close.** The shape follows: sections land where the designer's do, the
dark and lit stretches agree almost everywhere, and the choruses and stops
rise and fall with the show. It is brighter (1.4 to 1.6 times) and lights
other channels: the looks light the back, floor and wash where the designer
lit the towers, movers and bars on their own (Seven Nation Army's verses are
a march on the towers and movers over a dark stage; Riff Hammer at its
first step lights the back and floor too). The flashes on Out Of The Black's
stabs barely read: a library hit adds to the look, and the stage under a
stop is low. What would close more: a riff look that lights only the towers
and movers (Seven Nation Army, Sad But True, No One Knows), a hit that
reads on a dark stage (an absolute flash for stabs out of black), and
freeze and settle in `ignition-engine` (Stop and Stop Groove, done by the
app, not yet by this renderer).

Caveats: Out Of The Black's dump is the show as `voy-apply` held it, which
renders the same as the show before the cascade was cut back; the renderer
leaves out the hit shaping by role and strength, freeze and settle, and the
talking light (`ignition_engine::library`'s doc); both shows play on Room 138.

The renderer found a bug, fixed here: a plan's hit was pressed and let go in
the same instant, so it never reached the rig; the player now lets go after
the hit's beats or the generic Hit's `decay_beats`.
