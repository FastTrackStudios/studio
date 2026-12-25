# Ignition library reference

> Generated from the library files by `UPDATE_REFERENCE=1 cargo test -p ignition-library tests::reference`; don't edit it, edit the files. The guide is [README.md](README.md).
>
> **Factory library version 2026.12.24.1** · 14 looks, 4 holds, 1 overlays · 27 colour presets · 265 effects (265 venue-portable) and 26 song aliases · 6 generic actions · 12 roles · 3 example venues · 2 plans · 2 cue files

Files: looks, presets, roles, venues, plans and cues are `features/lighting/ignition/ignition-library/library/`; effects are `features/lighting/effects/light-effect-library/library/`. Status words: **wired** (the engine plays it today), **data** (stored and checked, documented, not yet read by the engine).

## Roles

| Role | Profile role | What it is | Why it matters | Falls back to |
|---|---|---|---|---|
| **key** | `Key` | Faces, from the front: who is singing or playing is seen. | Without it the audience can't see the band; no colour elsewhere substitutes. | wash |
| **wash** | `Wash` | The main colourable surface on stage: the mood. | Where a busker spends most of the night; carries the Back or Accent slot. | back → key |
| **back** | `Back` | Anything behind the band: back wall, cyc, upstage pars, the back of towers. | Separation from the background; the layer silhouettes and dark looks live on. | towers → bars → wash |
| **towers** | `Towers` | Vertical stacks of lamps upstage (a matrix with height). | Falls, climbs and staircases read on them; most rigs have none, so everything written for towers must also read on Back. | back |
| **bars** | `Bars` | Pixel bars and battens: wall bars, upstage battens. | The accent layer, where soft charted hits land. | floor → back |
| **floor** | `Floor` | Uplight and strips along the stage edge. | Kick drum and bass live here; it lifts the band from below. | bars → key |
| **beams** | `Beams` | Hard-edged movers, beams in haze. | Shape and motion over the room; parked or slow in quiet looks. | movers → back |
| **movers** | `Movers` | Anything that pans and tilts (wash or spot movers). | Motion and lead aim; where beams are missing they play the beam parts. | beams → back |
| **audience** | `Audience` | Audience wash and light on the room. | Opens the show to the room for big moments and talking. | house → wash |
| **blinders** | `Blinders` | Blinders facing the audience. | The top of a hit or an ending; never more than a few a song. | audience → wash |
| **strobe** | `Strobe` | Dedicated strobes. | Peaks only; capped by the venue's strobe ceiling. | wash → back |
| **house** | `House Lights` | The house lights. | Walk-in, talking and the end of the night. | — (a finding) |

## Looks (data)

| Look | Kind | Energy steps | Opens at focus | Default preset | Used by |
|---|---|---|---|---|---|
| [Black Out](#black-out) | hold | Black | dark | night | every show |
| [Blue Out](#blue-out) | hold | Blue | dark | night | every show |
| [Changeover](#changeover) | hold | Changeover | lead | night | the senior recital (2026-12-12): every changeover |
| [Cinematic Hang](#cinematic-hang) | look | Glow · Bloom · Bright · Slam | dark | night | DTLA Cinematic Intro 29–58; Drive To LA 5–20; Know Me intro; Not Too Much Longer intro |
| [Default](#default) | look | Soft · Even · Full | all | warm | Ignition's opening state (Realtime, no set) |
| [Dramatic Silhouette](#dramatic-silhouette) | look | Embers · Drive · Slam | silhouette | red | Sleeptalker; Sad But True storm; Seven Nation Army verses; WORST PART OF YOU instrumental and outro; Fire chorus 1; Know Me keytar; Hey! 31; Heart Isn't Ready chorus 1 |
| [Driving Chorus](#driving-chorus) | look | Chorus · Bigger · Biggest | all | warm | 17 of 18 recital songs |
| [Ember Fade](#ember-fade) | look | Coals · Sparkle · Glow | silhouette | warm | For You outro; Sleeptalker DownChorus; Berenstein Down Chorus and END; Heart Isn't Ready END |
| [Firelight](#firelight) | look | Embers · Burn · Blaze | all | fire | Fire |
| [Groove Drive](#groove-drive) | look | Groove · Push · Drive | all | warm | Berenstein; Figure It Out; Sad But True; No One Knows; Not Too Much Longer; Sleeptalker; Seven Nation Army; Better Strangers; WORST PART OF YOU; Hey! |
| [House / Talking](#house-talking) | overlay | Talk |  | white | Know Me outro |
| [Intimate Verse](#intimate-verse) | look | Bare · Close · Lifted | lead | cool | verses in about ten of the recital's songs |
| [Open Space](#open-space) | look | Hush · Search · Open | ambient | cool | bridges in about ten recital songs |
| [Payoff Wash](#payoff-wash) | look | Warm · Full · Flow | all | warm | For You bridge; Drive To LA Rainbow Road; Know Me chorus 2; Fire chorus 4 |
| [Peak Chaos](#peak-chaos) | look | Wild · Crazy · Strobe | dark | white | DTLA 67–79; Not Too Much Longer interludes; WORST PART OF YOU bridge 2; Hey!; Berenstein Refrain; Figure It Out Band IN; Better Strangers solo; No One Knows solo; Drive To LA 45–52; Out Of The Black hook |
| [Riff Hammer](#riff-hammer) | look | Pump · Hammer · Wall | all | amber | No One Knows; Out Of The Black intro; Seven Nation Army; Sleeptalker; She's American; Hey!; Berenstein |
| [Still Picture](#still-picture) | look | Low · Mid · Full | all | song | Drive To LA 1–4, 87–88; For You 18; Fire 65–66, 97; Know Me 109–124; Not Too Much Longer 62–65 |
| [Tide](#tide) | look | Swell · Tide · Flood | all | sea | Know Me; Not Too Much Longer; For You; Heart Isn't Ready |
| [Walk-in](#walk-in) | hold | Walk-in | dark | warm | every show |

### Black Out <a id="black-out"></a>

`looks/black-out.json` · hold

**Intent.** Every level out. A held state, not an effect.

**When.** Count-ins, changeovers, the start and end of the night; mid-song for a true stop (DTLA 1–28 is a Black Out).

**Avoid.** Use Stop for a band stop mid-song; it dims rather than blacks out.

| Role | Does | Slot | Black (0) |
|---|---|---|---|
| key | per the hold | front | 0 |
| wash | per the hold | accent | 0 |
| back | per the hold | back | 0 |

Steps: **Black**: everything out

| Focus | Does |
|---|---|
| dark (opens here) | no front light at all: the look's back and beams only |
| silhouette | front off, back lifted so the band reads as shapes |
| ambient | key low (about 30%) on everyone |
| lead | key full on the lead point(s), the rest at ambient |
| all | key full on the whole band |

Hit strength by energy: 0→0.

### Blue Out <a id="blue-out"></a>

`looks/blue-out.json` · hold

**Intent.** Changeovers in the dark: everything at a low blue so the band can move safely.

**When.** Count-ins, changeovers, the start and end of the night; mid-song for a true stop (DTLA 1–28 is a Black Out).

**Avoid.** Use Stop for a band stop mid-song; it dims rather than blacks out.

| Role | Does | Slot | Blue (0) |
|---|---|---|---|
| key | per the hold | front | · |
| wash | per the hold | accent | 0.2 |
| back | per the hold | back | 0.2 |

Steps: **Blue**: the bluest wash at 20%

| Focus | Does |
|---|---|
| dark (opens here) | no front light at all: the look's back and beams only |
| silhouette | front off, back lifted so the band reads as shapes |
| ambient | key low (about 30%) on everyone |
| lead | key full on the lead point(s), the rest at ambient |
| all | key full on the whole band |

Hit strength by energy: 0→0.

### Changeover <a id="changeover"></a>

`looks/changeover.json` · hold

**Intent.** Between songs: a subtle special on the lead and a soft blue-out on everything else, never black, so the room stays with the artist while the band resets.

**When.** Every song-to-song transition: the count-in before a song and the tail after its last hit. A recital or a singer-songwriter set, where the artist stays on stage.

**Avoid.** Fast changes: it fades in over a bar or more, because tower blinders and other slow lamps can't follow a cut. Use Blue Out when the lead leaves the stage too.

| Role | Does | Slot | Changeover (0) |
|---|---|---|---|
| key | the lead only, warm and low (about 30%) | front | 0.3 |
| wash | per the hold | accent | 0.2 |
| back | per the hold | back | 0.2 |

Steps: **Changeover**: the lead in a warm special at 30%, the rest of the rig in deep blue at 20%

| Focus | Does |
|---|---|
| dark | no front light at all: the look's back and beams only |
| silhouette | front off, back lifted so the band reads as shapes |
| ambient | key low (about 30%) on everyone |
| lead (opens here) | key full on the lead point(s), the rest at ambient |
| all | key full on the whole band |

Hit strength by energy: 0→0.

### Cinematic Hang <a id="cinematic-hang"></a>

`looks/cinematic-hang.json` · look

**Intent.** A low hanging picture that breathes: light hangs at the back, every lamp on its own slow cycle, so the stage glows rather than pulses. Hits are glimmers that grow with energy.

**When.** Cinematic intros, pads, the first minutes of a show, intros that grow over many bars (DTLA 29–58, Drive To LA 5–20).

**Avoid.** Anything with a groove: it never follows the drums. Don't use for a chorus.

| Role | Does | Slot | Glow (0.2) | Bloom (0.45) | Bright (0.75) | Slam (1) |
|---|---|---|---|---|---|---|
| key | off, or low on the lead with Lead focus | front | · | · | · | 0.7 |
| wash | low, Accent slot, breathing | accent | 0.1 | 0.2 | 0.4 | 0.8 |
| back | hangs low, each lamp breathing slowly on its own cycle | back | 0.3 | 0.45 | 0.7 | 1 |
| towers | as back: glowing like embers | back | · | · | · | · |
| bars | dim, Accent slot, blooms on chords | accent | 0.1 | 0.3 | 0.5 | 1 |
| floor | off until Bright | accent | · | · | 0.3 | 0.7 |
| beams | parked low on the back wall, or off | back | · | · | 0.3 | 1 |
| movers | parked | back | · | · | · | · |
| audience | off | front | · | · | · | · |
| blinders | never | hit | · | · | · | · |
| strobe | never | hit | · | · | · | · |
| house | off | front | · | · | · | · |

Steps: **Glow**: back lamps glowing on their own slow cycles; **Bloom**: brighter glow, the bars blooming on chords; **Bright**: the back up, floor in, beams waking on the back wall; **Slam**: everything up for the payoff

| Focus | Does |
|---|---|
| dark (opens here) | no front light at all: the look's back and beams only |
| silhouette | front off, back lifted so the band reads as shapes |
| ambient | key low (about 30%) on everyone |
| lead | key full on the lead point(s), the rest at ambient |
| all | key full on the whole band |

Under it: `glow`/`ember` on back, towers from Glow; `beams`/`drift` on beams from Bright.

| Action | Energy | Weight | Any of | Picks from |
|---|---|---|---|---|
| hit | 0–0.6 | light | glimmer, sparkle, radio, bloom | bar sparkle, bloom, colour sparkle, cyc wave, dark sparkle, dtla chord swell … (22 in all) |
| hit | 0.55–0.9 | medium | soft-bump, colour-bump, back-stab | back stab, colour bump |
| hit | 0.85–1 | heavy | flash, blast | blast, blinder hit, flash, lightning strike, ootb reveal, sa explode … (10 in all) |
| fill | 0–0.4 | light | fill | call response, tilt ripple |
| fill | 0.35–0.7 | medium | fill | meteor, paparazzi, random strobe pops, sweep |
| fill | 0.65–1 | heavy | fill, strobe | blinder chase, bs strobe, chase eighths, dtla crazy chase, dtla jitter build, dtla strobe … (21 in all) |
| build | 0–0.4 | light | build, riser | drive tilt down, hey lift, strip fill, wall bands |
| build | 0.35–0.7 | medium | build, riser | beam rise, build, hir circle, sa tempo chase, spiral, staircase … (9 in all) |
| build | 0.65–1 | heavy | build, riser | dtla jitter build, fire wobble, fy strobe build, hir eighth build, ootb charge, rig build … (8 in all) |
| stop | 0–1 | light | stop-fx, drain, fade | dissolve, drain, drain and hold, fire dying, fire red orange, fy colour fade … (10 in all) |
| ending | 0–0.5 | light | fade, swell | bloom, cyc wave, dissolve, dtla chord swell, fire dying, fire red orange … (10 in all) |
| ending | 0.45–1 | heavy | final, blast | blast, blinder hit, ootb reveal, sa explode, stab, strobe burst … (8 in all) |

Hit strength by energy: 0→0.15, 0.5→0.35, 0.8→0.6, 1→1.
Include: glimmer, bloom, radio. Exclude: strobe, chaos.

### Default <a id="default"></a>

`looks/default.json` · look

**Intent.** The stage simply lit: the whole band in an even key, the wash and the back at a comfortable level, the room ready for anything. What Ignition opens on, and where every hit, fill, build and stop plays.

**When.** Opening Ignition with no set, a rehearsal, a song nobody has programmed yet; anywhere a plain, even stage is right.

**Avoid.** Shows with a programmed look for the moment; a held state (use Walk-in or Blue Out for those).

| Role | Does | Slot | Soft (0.2) | Even (0.6) | Full (1) |
|---|---|---|---|---|---|
| key | even on the whole band (Front slot) | front | 0.6 | 0.85 | 1 |
| wash | Accent slot, at a comfortable level | accent | 0.25 | 0.4 | 0.55 |
| back | Back slot, steady, slow breathe | back | 0.25 | 0.4 | 0.6 |
| towers | with the back | back | · | 0.35 | 0.5 |
| bars | dim, with the accent | accent | · | 0.2 | 0.35 |
| floor | dim | accent | · | · | · |
| beams | off, then low at the top step | back | · | · | 0.25 |
| movers | slow drift | back | · | · | · |
| audience | off | front | · | · | · |
| blinders | hits only | hit | · | · | · |
| strobe | never | hit | · | · | · |
| house | off | front | · | · | · |

Steps: **Soft**: the band lit evenly, the back low; **Even**: the band and the room evenly up; **Full**: everything up, the back bright

| Focus | Does |
|---|---|
| dark | no front light at all: the look's back and beams only |
| silhouette | front off, back lifted so the band reads as shapes |
| ambient | key low (about 30%) on everyone |
| lead | key full on the lead point(s), the rest at ambient |
| all (opens here) | key full on the whole band |

Under it: `breathe` on back from Soft.

| Action | Energy | Weight | Any of | Picks from |
|---|---|---|---|---|
| hit | 0.2–0.6 | medium | punch | punch |
| hit | 0.56–1 | heavy | punch, blast | blast, blinder hit, ootb reveal, sa explode, stab, strobe burst … (8 in all) |
| fill | 0.2–1 | medium | sweep | fy sweep, pan dim, pan sweep, sweep, wall sweep |
| build | 0.2–1 | medium | white-climb | white climb |
| stop | 0.2–1 | light | stop-fx, drain | drain, drain and hold, lift off, strip drain |
| ending | 0.2–0.6 | light | fade, swell | bloom, cyc wave, dissolve, dtla chord swell, fire dying, fire red orange … (10 in all) |
| ending | 0.56–1 | heavy | final, blast | blast, blinder hit, ootb reveal, sa explode, stab, strobe burst … (8 in all) |

Hit strength by energy: 0.2→0.6, 1→1.
Include: none. Exclude: strobe, chaos.

### Dramatic Silhouette <a id="dramatic-silhouette"></a>

`looks/dramatic-silhouette.json` · look

**Intent.** The band seen only as shapes: light comes from behind (back, towers, beams through haze), faces stay dark. Drama without exposure.

**When.** Dark, heavy verses and riffs, storms, the opening of an act, any section the band should not be seen (Sleeptalker, Seven Nation Army verses).

**Avoid.** Front-lighting hits: every hit stays on the back (back stab, mover pop). Never a blast that lights faces.

| Role | Does | Slot | Embers (0.2) | Drive (0.6) | Slam (1) |
|---|---|---|---|---|---|
| key | off (focus clipped to Silhouette) | front | · | · | · |
| wash | off or very low | accent | · | · | · |
| back | the picture: Back slot, deep | back | 0.3 | 0.7 | 1 |
| towers | deep, riff effects ride here | back | 0.3 | 0.7 | 1 |
| bars | Accent slot, low | accent | · | 0.4 | 1 |
| floor | off or embers | accent | · | · | · |
| beams | through haze from behind, slow | back | 0.2 | 0.6 | 1 |
| movers | behind the band, low tilt | back | · | · | · |
| audience | off | front | · | · | · |
| blinders | only on the top step, from behind | hit | · | · | · |
| strobe | top step only, back only | hit | · | · | · |
| house | off | front | · | · | · |

Steps: **Embers**: deep low back light, shapes barely there; **Drive**: back up and moving; **Slam**: back at full, beams fanned

| Focus | Does |
|---|---|
| dark | no front light at all: the look's back and beams only |
| silhouette (opens here) | front off, back lifted so the band reads as shapes |
| ambient | key low (about 30%) on everyone |
| lead | one narrow key on the lead only; everyone else stays a shape |
| all | refused: this look is clipped to Silhouette (the busker can still override) |

Under it: `lightning`/`storm`/`back` on back from Slam; `drums`/`snare` on back, towers from Drive; `pulse`/`beat`/`chorus` on back from Embers; `bass`/`breathe`/`swell-bass` on bars from Embers; `beams`/`drift` on beams from Embers.

| Action | Energy | Weight | Any of | Picks from |
|---|---|---|---|---|
| hit | 0.2–0.48 | light | glimmer, radio | bar sparkle, colour sparkle, dtla glow, dtla radio, fy embers, glimmer … (17 in all) |
| hit | 0.44–0.76 | medium | back-stab, mover-pop | back stab, drive tilt drop, fly in, mover pop |
| hit | 0.72–1 | heavy | back-stab, lightning | lightning strike |
| fill | 0.2–0.52 | light | fill | call response, tilt ripple |
| fill | 0.48–0.76 | medium | fill | meteor, paparazzi, random strobe pops, sweep |
| fill | 0.72–1 | heavy | fill, strobe | blinder chase, bs strobe, chase eighths, dtla crazy chase, dtla jitter build, dtla strobe … (21 in all) |
| build | 0.2–0.52 | light | build, riser | drive tilt down, hey lift, strip fill, wall bands |
| build | 0.48–0.76 | medium | build, riser | beam rise, build, hir circle, sa tempo chase, spiral, staircase … (9 in all) |
| build | 0.72–1 | heavy | build, riser | dtla jitter build, fire wobble, fy strobe build, hir eighth build, ootb charge, rig build … (8 in all) |
| stop | 0.2–1 | light | stop-fx, drain | drain, drain and hold, lift off, strip drain |
| ending | 0.2–0.6 | light | fade, swell | bloom, cyc wave, dissolve, dtla chord swell, fire dying, fire red orange … (10 in all) |
| ending | 0.56–1 | heavy | final, blast | blast, blinder hit, ootb reveal, sa explode, stab, strobe burst … (8 in all) |

Hit strength by energy: 0.2→0.25, 0.6→0.6, 1→1.
Include: silhouette-safe, back-stab, mover-pop, lightning. Exclude: all, key, blinder, flash, blast.

### Driving Chorus <a id="driving-chorus"></a>

`looks/driving-chorus.json` · look

**Intent.** The default chorus: back on the beat, beams fanning, wall throbbing on the half note, floor splitting centre-out, faces 80–90%, glints at the top.

**When.** Choruses in 17 of the 18 recital songs.

**Avoid.** Verses: it spends the chorus's energy too early.

| Role | Does | Slot | Chorus (0.2) | Bigger (0.6) | Biggest (1) |
|---|---|---|---|---|---|
| key | 80–90%, Front slot | front | 0.8 | 0.85 | 0.9 |
| wash | Accent slot, on the beat | accent | 0.7 | 0.85 | 1 |
| back | on the beat, Back slot | back | 0.7 | 0.85 | 1 |
| towers | falling or climbing on the beat | back | · | · | · |
| bars | half-note throb | accent | 0.6 | 0.8 | 1 |
| floor | centre-out split on the beat | accent | 0.6 | 0.8 | 1 |
| beams | fanning, open | back | 0.6 | 0.8 | 1 |
| movers | fanning | back | · | · | · |
| audience | top step: on | front | · | · | 0.5 |
| blinders | top step accents | hit | · | · | · |
| strobe | never by default | hit | · | · | · |
| house | off | front | · | · | · |

Steps: **Chorus**: the chorus on the beat; **Bigger**: wider beams, glints; **Biggest**: everything, the room in

| Focus | Does |
|---|---|
| dark | no front light at all: the look's back and beams only |
| silhouette | front off, back lifted so the band reads as shapes |
| ambient | key low (about 30%) on everyone |
| lead | key full on the lead point(s), the rest at ambient |
| all (opens here) | key full on the whole band |

Under it: `pulse`/`beat` on back, wash from Chorus; `beams`/`fan` on beams from Chorus; `drums`/`kick`/`floor` on floor from Chorus; `drums`/`snare`/`crack` on towers from Chorus; `glint`/`sparkle`/`white` on bars from Bigger.

| Action | Energy | Weight | Any of | Picks from |
|---|---|---|---|---|
| hit | 0.2–0.36 | light | glimmer, sparkle, radio, bloom | bar sparkle, bloom, colour sparkle, cyc wave, dark sparkle, dtla chord swell … (22 in all) |
| hit | 0.32–0.64 | medium | soft-bump, colour-bump, back-stab, mover-pop | back stab, colour bump, drive tilt drop, fly in, mover pop |
| hit | 0.6–1 | heavy | flash, blast, blinder | blast, blinder chase, blinder hit, flash, lightning strike, ootb reveal … (11 in all) |
| fill | 0.2–0.52 | light | fill | call response, tilt ripple |
| fill | 0.48–0.76 | medium | fill | meteor, paparazzi, random strobe pops, sweep |
| fill | 0.72–1 | heavy | fill, strobe | blinder chase, bs strobe, chase eighths, dtla crazy chase, dtla jitter build, dtla strobe … (21 in all) |
| build | 0.2–0.52 | light | build, riser | drive tilt down, hey lift, strip fill, wall bands |
| build | 0.48–0.76 | medium | build, riser | beam rise, build, hir circle, sa tempo chase, spiral, staircase … (9 in all) |
| build | 0.72–1 | heavy | build, riser | dtla jitter build, fire wobble, fy strobe build, hir eighth build, ootb charge, rig build … (8 in all) |
| stop | 0.2–1 | light | stop-fx, drain | drain, drain and hold, lift off, strip drain |
| ending | 0.2–0.6 | light | fade, swell | bloom, cyc wave, dissolve, dtla chord swell, fire dying, fire red orange … (10 in all) |
| ending | 0.56–1 | heavy | final, blast | blast, blinder hit, ootb reveal, sa explode, stab, strobe burst … (8 in all) |

Hit strength by energy: 0.2→0.55, 1→1.

### Ember Fade <a id="ember-fade"></a>

`looks/ember-fade.json` · look

**Intent.** What is left when the song burns down: embers at the foot of the back, sparkles, everything fading.

**When.** Down choruses, outros, the last chord ringing out (For You outro, Sleeptalker DownChorus, Berenstein END).

**Avoid.** Anything that needs to grow: this look only goes down.

| Role | Does | Slot | Coals (0.2) | Sparkle (0.6) | Glow (1) |
|---|---|---|---|---|---|
| key | low on the lead or off | front | · | · | · |
| wash | off | accent | · | · | · |
| back | embers at the foot, breathing | back | 0.15 | 0.3 | 0.5 |
| towers | bottom lamps only, glowing | back | 0.15 | 0.3 | 0.5 |
| bars | sparkles | accent | · | 0.3 | 0.4 |
| floor | embers | accent | · | · | 0.3 |
| beams | off | back | · | · | · |
| movers | off | back | · | · | · |
| audience | off | front | · | · | · |
| blinders | never | hit | · | · | · |
| strobe | never | hit | · | · | · |
| house | off | front | · | · | · |

Steps: **Coals**: a few lamps glowing at the foot; **Sparkle**: embers with sparkles over them; **Glow**: a warm glow across the back

| Focus | Does |
|---|---|
| dark | no front light at all: the look's back and beams only |
| silhouette (opens here) | front off, back lifted so the band reads as shapes |
| ambient | key low (about 30%) on everyone |
| lead | key full on the lead point(s), the rest at ambient |
| all | key full on the whole band |

Under it: `ember`/`sparkle` on back, towers, bars from Coals.

| Action | Energy | Weight | Any of | Picks from |
|---|---|---|---|---|
| hit | 0.2–1 | light | glimmer, sparkle, bloom | bar sparkle, bloom, colour sparkle, cyc wave, dark sparkle, dtla chord swell … (21 in all) |
| fill | 0.2–1 | light | sparkle, fill | bar sparkle, call response, colour sparkle, dark sparkle, fy embers, glint … (15 in all) |
| build | 0.2–0.52 | light | build, riser | drive tilt down, hey lift, strip fill, wall bands |
| build | 0.48–0.76 | medium | build, riser | beam rise, build, hir circle, sa tempo chase, spiral, staircase … (9 in all) |
| build | 0.72–1 | heavy | build, riser | dtla jitter build, fire wobble, fy strobe build, hir eighth build, ootb charge, rig build … (8 in all) |
| stop | 0.2–1 | light | stop-fx, drain | drain, drain and hold, lift off, strip drain |
| ending | 0.2–1 | light | fade, ring-out | dissolve, fire dying, fire red orange, fy colour fade, lift off, ring out … (7 in all) |

Hit strength by energy: 0.2→0.15, 1→0.35.
Include: ember, sparkle, fade. Exclude: strobe, blast, flash, chaos.

### Firelight <a id="firelight"></a>

`looks/firelight.json` · look

**Intent.** Something burning: flames licking up the back, sparks on the bars, the floor punching on the kick, warm all through; grows from embers to a blaze.

**When.** Burning, warm rock sections (Fire), and any section whose song is about heat.

**Avoid.** Cool, calm or sad sections: it is never quiet.

| Role | Does | Slot | Embers (0.2) | Burn (0.6) | Blaze (1) |
|---|---|---|---|---|---|
| key | on (Front slot) | front | 0.5 | 0.8 | 0.9 |
| wash | Back slot, warm | accent | · | 0.5 | 0.8 |
| back | flames licking up | back | 0.5 | 0.85 | 1 |
| towers | as back: flames | back | · | · | · |
| bars | Accent slot, sparks | accent | 0.3 | 0.6 | 0.9 |
| floor | kick punches | accent | 0.3 | 0.7 | 0.9 |
| beams | drifting, from Burn | back | · | 0.4 | 0.8 |
| movers | drifting | back | · | · | · |
| audience | off | front | · | · | · |
| blinders | top step accents only | hit | · | · | · |
| strobe | never | hit | · | · | · |
| house | off | front | · | · | · |

Steps: **Embers**: low flames on the back, sparks; **Burn**: flames up the back, the floor punching; **Blaze**: the whole rig burning

| Focus | Does |
|---|---|
| dark | no front light at all: the look's back and beams only |
| silhouette | front off, back lifted so the band reads as shapes |
| ambient | key low (about 30%) on everyone |
| lead | key full on the lead point(s), the rest at ambient |
| all (opens here) | key full on the whole band |

Under it: `fire`/`flicker`/`warm` on back, towers from Embers; `sparkle`/`glimmer` on bars from Embers; `drums`/`kick`/`floor` on floor from Embers; `beams`/`drift` on beams from Burn.

| Action | Energy | Weight | Any of | Picks from |
|---|---|---|---|---|
| hit | 0.2–0.48 | light | glimmer, sparkle, radio, bloom | bar sparkle, bloom, colour sparkle, cyc wave, dark sparkle, dtla chord swell … (22 in all) |
| hit | 0.44–0.76 | medium | soft-bump, colour-bump, back-stab, mover-pop | back stab, colour bump, drive tilt drop, fly in, mover pop |
| hit | 0.72–1 | heavy | flash, blast, blinder | blast, blinder chase, blinder hit, flash, lightning strike, ootb reveal … (11 in all) |
| fill | 0.2–0.52 | light | fill | call response, tilt ripple |
| fill | 0.48–0.76 | medium | fill | meteor, paparazzi, random strobe pops, sweep |
| fill | 0.72–1 | heavy | fill, strobe | blinder chase, bs strobe, chase eighths, dtla crazy chase, dtla jitter build, dtla strobe … (21 in all) |
| build | 0.2–0.52 | light | build, riser | drive tilt down, hey lift, strip fill, wall bands |
| build | 0.48–0.76 | medium | build, riser | beam rise, build, hir circle, sa tempo chase, spiral, staircase … (9 in all) |
| build | 0.72–1 | heavy | build, riser | dtla jitter build, fire wobble, fy strobe build, hir eighth build, ootb charge, rig build … (8 in all) |
| stop | 0.2–1 | light | stop-fx, drain | drain, drain and hold, lift off, strip drain |
| ending | 0.2–0.6 | light | fade, swell | bloom, cyc wave, dissolve, dtla chord swell, fire dying, fire red orange … (10 in all) |
| ending | 0.56–1 | heavy | final, blast | blast, blinder hit, ootb reveal, sa explode, stab, strobe burst … (8 in all) |

Hit strength by energy: 0.2→0.35, 1→0.8.
Include: fire, drums. Exclude: cool.

### Groove Drive <a id="groove-drive"></a>

`looks/groove-drive.json` · look

**Intent.** The stage follows the drummer: backbeat on the back, snare cracks on the towers, kick on the floor, beams drifting, faces on.

**When.** Grooving verses and riffs (Berenstein, Figure It Out, Sad But True, Seven Nation Army).

**Avoid.** A section with no drums: nothing to follow.

| Role | Does | Slot | Groove (0.2) | Push (0.6) | Drive (1) |
|---|---|---|---|---|---|
| key | on (Front slot) | front | 0.7 | 0.8 | 0.9 |
| wash | Back slot, pushed by the kick | accent | 0.4 | 0.6 | 0.8 |
| back | backbeat: odd/even on 2 and 4 | back | 0.5 | 0.7 | 1 |
| towers | snare cracks from the top | back | · | · | · |
| bars | Accent slot, ticking | accent | · | 0.5 | 0.8 |
| floor | kick punches | accent | 0.4 | 0.6 | 0.8 |
| beams | drifting slowly | back | · | 0.4 | 0.7 |
| movers | drifting | back | · | · | · |
| audience | off | front | · | · | · |
| blinders | top step accents only | hit | · | · | · |
| strobe | never | hit | · | · | · |
| house | off | front | · | · | · |

Steps: **Groove**: drums felt on back and floor; **Push**: drums seen everywhere; **Drive**: full drive

| Focus | Does |
|---|---|
| dark | no front light at all: the look's back and beams only |
| silhouette | front off, back lifted so the band reads as shapes |
| ambient | key low (about 30%) on everyone |
| lead | key full on the lead point(s), the rest at ambient |
| all (opens here) | key full on the whole band |

Under it: `drums`/`kick`/`floor` on floor from Groove; `drums`/`snare` on towers, back from Groove; `beams`/`drift` on beams from Push; `pulse`/`bars`/`beat` on bars from Push.

| Action | Energy | Weight | Any of | Picks from |
|---|---|---|---|---|
| hit | 0.2–0.48 | light | glimmer, sparkle, radio, bloom | bar sparkle, bloom, colour sparkle, cyc wave, dark sparkle, dtla chord swell … (22 in all) |
| hit | 0.44–0.76 | medium | soft-bump, colour-bump, back-stab, mover-pop | back stab, colour bump, drive tilt drop, fly in, mover pop |
| hit | 0.72–1 | heavy | flash, blast, blinder | blast, blinder chase, blinder hit, flash, lightning strike, ootb reveal … (11 in all) |
| fill | 0.2–0.52 | light | fill | call response, tilt ripple |
| fill | 0.48–0.76 | medium | fill | meteor, paparazzi, random strobe pops, sweep |
| fill | 0.72–1 | heavy | fill, strobe | blinder chase, bs strobe, chase eighths, dtla crazy chase, dtla jitter build, dtla strobe … (21 in all) |
| build | 0.2–0.52 | light | build, riser | drive tilt down, hey lift, strip fill, wall bands |
| build | 0.48–0.76 | medium | build, riser | beam rise, build, hir circle, sa tempo chase, spiral, staircase … (9 in all) |
| build | 0.72–1 | heavy | build, riser | dtla jitter build, fire wobble, fy strobe build, hir eighth build, ootb charge, rig build … (8 in all) |
| stop | 0.2–1 | light | stop-fx, drain | drain, drain and hold, lift off, strip drain |
| ending | 0.2–0.6 | light | fade, swell | bloom, cyc wave, dissolve, dtla chord swell, fire dying, fire red orange … (10 in all) |
| ending | 0.56–1 | heavy | final, blast | blast, blinder hit, ootb reveal, sa explode, stab, strobe burst … (8 in all) |

Hit strength by energy: 0.2→0.35, 1→0.8.
Include: drums. Exclude: chaos.

### House / Talking <a id="house-talking"></a>

`looks/house-talking.json` · overlay

**Intent.** The band talks to the room: a white key on the talking point, the audience and house up, laid over whatever plays at its own level; the Energy fader and the focus don't touch it. The main page's Talking toggle.

**When.** Between songs, thank-yous, Know Me outro.

**Avoid.** Music that needs a look; it is a layer, never the look.

**Level.** 1, over whatever plays, whatever the Energy fader and the focus.

| Role | Does | Slot | Talk (0) |
|---|---|---|---|
| key | full, white, on the talking point (Front slot) | front | 1 |
| audience | up | front | 0.6 |
| house | up | front | 0.6 |

Steps: **Talk**: faces at the talking point and the room lit

| Focus | Does |
|---|---|

Hit strength by energy: 0→0.
Include: none. Exclude: strobe, chaos, blast, blinder.

### Intimate Verse <a id="intimate-verse"></a>

`looks/intimate-verse.json` · look

**Intent.** Close and warm: the singer lit, the back low with slow movement, the room drawn in.

**When.** Verses in most songs, quiet bridges with a singer.

**Avoid.** Big hits; if the verse has a groove, use Groove Drive at its lowest step instead.

| Role | Does | Slot | Bare (0.2) | Close (0.6) | Lifted (1) |
|---|---|---|---|---|---|
| key | warm on the lead (Front slot), the rest low | front | 0.6 | 0.8 | 1 |
| wash | low, Back slot | accent | · | 0.25 | 0.4 |
| back | low, slow drift | back | 0.2 | 0.35 | 0.55 |
| towers | low, slow | back | · | · | · |
| bars | dim | accent | · | 0.2 | 0.35 |
| floor | off or dim | accent | · | · | · |
| beams | low and slow, or off | back | · | · | 0.25 |
| movers | slow drift | back | · | · | · |
| audience | off | front | · | · | · |
| blinders | never | hit | · | · | · |
| strobe | never | hit | · | · | · |
| house | off | front | · | · | · |

Steps: **Bare**: the lead and a dim back; **Close**: the lead, a warm back drifting; **Lifted**: the band in, the back lifted

| Focus | Does |
|---|---|
| dark | no front light at all: the look's back and beams only |
| silhouette | front off, back lifted so the band reads as shapes |
| ambient | key low (about 30%) on everyone |
| lead (opens here) | key full on the lead point(s), the rest at ambient |
| all | key full on the whole band |

Under it: `breathe` on back from Bare; `beams`/`circle` on beams from Lifted.

| Action | Energy | Weight | Any of | Picks from |
|---|---|---|---|---|
| hit | 0.2–0.68 | light | glimmer, sparkle, radio, bloom | bar sparkle, bloom, colour sparkle, cyc wave, dark sparkle, dtla chord swell … (22 in all) |
| hit | 0.64–1 | medium | soft-bump, colour-bump | colour bump |
| fill | 0.2–1 | light | fill, ripple | call response, hey kalimba, hir ripple, tilt ripple |
| build | 0.2–0.52 | light | build, riser | drive tilt down, hey lift, strip fill, wall bands |
| build | 0.48–0.76 | medium | build, riser | beam rise, build, hir circle, sa tempo chase, spiral, staircase … (9 in all) |
| build | 0.72–1 | heavy | build, riser | dtla jitter build, fire wobble, fy strobe build, hir eighth build, ootb charge, rig build … (8 in all) |
| stop | 0.2–1 | light | stop-fx, drain | drain, drain and hold, lift off, strip drain |
| ending | 0.2–0.6 | light | fade, swell | bloom, cyc wave, dissolve, dtla chord swell, fire dying, fire red orange … (10 in all) |
| ending | 0.56–1 | heavy | final, blast | blast, blinder hit, ootb reveal, sa explode, stab, strobe burst … (8 in all) |

Hit strength by energy: 0.2→0.15, 1→0.45.
Include: none. Exclude: strobe, blast, chaos, blinder.

### Open Space <a id="open-space"></a>

`looks/open-space.json` · look

**Intent.** The room opens up: wide slow beams over the audience, the back low with a slow diagonal or eclipse, the front down.

**When.** Bridges, breakdowns that breathe (about ten recital bridges).

**Avoid.** Driving sections: nothing here follows the beat.

| Role | Does | Slot | Hush (0.2) | Search (0.6) | Open (1) |
|---|---|---|---|---|---|
| key | down, ambient at most | front | · | · | · |
| wash | low | accent | · | · | 0.3 |
| back | low, slow diagonal or eclipse | back | 0.2 | 0.35 | 0.5 |
| towers | slow diagonal | back | · | · | · |
| bars | dim | accent | · | · | · |
| floor | off | accent | · | · | · |
| beams | wide, slow, over the room | back | 0.3 | 0.6 | 0.9 |
| movers | searchlights over the audience | back | · | · | · |
| audience | low | front | · | 0.2 | 0.4 |
| blinders | never | hit | · | · | · |
| strobe | never | hit | · | · | · |
| house | off | front | · | · | · |

Steps: **Hush**: almost nothing, beams barely moving; **Search**: beams searching the room; **Open**: wide beams, the room lit

| Focus | Does |
|---|---|
| dark | no front light at all: the look's back and beams only |
| silhouette | front off, back lifted so the band reads as shapes |
| ambient (opens here) | key low (about 30%) on everyone |
| lead | key full on the lead point(s), the rest at ambient |
| all | key full on the whole band |

Under it: `beams`/`searchlight` on beams, movers from Hush; `negative`/`diagonal` on back, towers from Search.

| Action | Energy | Weight | Any of | Picks from |
|---|---|---|---|---|
| hit | 0.2–0.76 | light | glimmer, sparkle, radio, bloom | bar sparkle, bloom, colour sparkle, cyc wave, dark sparkle, dtla chord swell … (22 in all) |
| hit | 0.72–1 | medium | mover-pop, soft-bump | drive tilt drop, fly in, mover pop |
| fill | 0.2–0.52 | light | fill | call response, tilt ripple |
| fill | 0.48–0.76 | medium | fill | meteor, paparazzi, random strobe pops, sweep |
| fill | 0.72–1 | heavy | fill, strobe | blinder chase, bs strobe, chase eighths, dtla crazy chase, dtla jitter build, dtla strobe … (21 in all) |
| build | 0.2–0.52 | light | build, riser | drive tilt down, hey lift, strip fill, wall bands |
| build | 0.48–0.76 | medium | build, riser | beam rise, build, hir circle, sa tempo chase, spiral, staircase … (9 in all) |
| build | 0.72–1 | heavy | build, riser | dtla jitter build, fire wobble, fy strobe build, hir eighth build, ootb charge, rig build … (8 in all) |
| stop | 0.2–1 | light | stop-fx, drain | drain, drain and hold, lift off, strip drain |
| ending | 0.2–0.6 | light | fade, swell | bloom, cyc wave, dissolve, dtla chord swell, fire dying, fire red orange … (10 in all) |
| ending | 0.56–1 | heavy | final, blast | blast, blinder hit, ootb reveal, sa explode, stab, strobe burst … (8 in all) |

Hit strength by energy: 0.2→0.2, 1→0.55.
Include: searchlight. Exclude: strobe, chaos.

### Payoff Wash <a id="payoff-wash"></a>

`looks/payoff-wash.json` · look

**Intent.** Everything on, flowing and wide: the release the song has been building to.

**When.** Last choruses, payoff bridges (For You bridge, Drive To LA Rainbow Road, Know Me chorus 2).

**Avoid.** Early in a song: once everything is on, nothing is left to grow into.

| Role | Does | Slot | Warm (0.2) | Full (0.6) | Flow (1) |
|---|---|---|---|---|---|
| key | full, Front slot | front | 0.8 | 0.9 | 1 |
| wash | full, flowing colour | accent | 0.7 | 0.9 | 1 |
| back | full, slow colour movement | back | 0.7 | 0.9 | 1 |
| towers | flowing waves | back | · | · | · |
| bars | flowing | accent | 0.6 | 0.9 | 1 |
| floor | on | accent | 0.5 | 0.8 | 1 |
| beams | wide sweeps | back | 0.6 | 0.9 | 1 |
| movers | wide sweeps | back | · | · | · |
| audience | on | front | · | 0.4 | 0.6 |
| blinders | final hit only | hit | · | · | · |
| strobe | never | hit | · | · | · |
| house | off | front | · | · | · |

Steps: **Warm**: everything on, warm; **Full**: everything at full; **Flow**: full and flowing over the room

| Focus | Does |
|---|---|
| dark | no front light at all: the look's back and beams only |
| silhouette | front off, back lifted so the band reads as shapes |
| ambient | key low (about 30%) on everyone |
| lead | key full on the lead point(s), the rest at ambient |
| all (opens here) | key full on the whole band |

Under it: `colour`/`fade` on wash, back from Warm; `beams`/`sweep` on beams from Full; `drums`/`kick`/`floor` on floor from Warm; `drums`/`snare`/`crack` on towers from Warm; `glint`/`sparkle`/`white` on bars from Full.

| Action | Energy | Weight | Any of | Picks from |
|---|---|---|---|---|
| hit | 0.2–0.36 | light | glimmer, sparkle, radio, bloom | bar sparkle, bloom, colour sparkle, cyc wave, dark sparkle, dtla chord swell … (22 in all) |
| hit | 0.32–0.6 | medium | soft-bump, colour-bump, back-stab, mover-pop | back stab, colour bump, drive tilt drop, fly in, mover pop |
| hit | 0.56–1 | heavy | flash, blast, blinder | blast, blinder chase, blinder hit, flash, lightning strike, ootb reveal … (11 in all) |
| fill | 0.2–0.52 | light | fill | call response, tilt ripple |
| fill | 0.48–0.76 | medium | fill | meteor, paparazzi, random strobe pops, sweep |
| fill | 0.72–1 | heavy | fill, strobe | blinder chase, bs strobe, chase eighths, dtla crazy chase, dtla jitter build, dtla strobe … (21 in all) |
| build | 0.2–0.52 | light | build, riser | drive tilt down, hey lift, strip fill, wall bands |
| build | 0.48–0.76 | medium | build, riser | beam rise, build, hir circle, sa tempo chase, spiral, staircase … (9 in all) |
| build | 0.72–1 | heavy | build, riser | dtla jitter build, fire wobble, fy strobe build, hir eighth build, ootb charge, rig build … (8 in all) |
| stop | 0.2–1 | light | stop-fx, drain | drain, drain and hold, lift off, strip drain |
| ending | 0.2–0.6 | light | fade, swell | bloom, cyc wave, dissolve, dtla chord swell, fire dying, fire red orange … (10 in all) |
| ending | 0.56–1 | heavy | final, blast | blast, blinder hit, ootb reveal, sa explode, stab, strobe burst … (8 in all) |

Hit strength by energy: 0.2→0.6, 1→1.
Include: none. Exclude: chaos, stutter.

### Peak Chaos <a id="peak-chaos"></a>

`looks/peak-chaos.json` · look

**Intent.** Controlled madness: sixteenth stutters, crazy beams, strobe on the top step.

**When.** Solos, 'go crazy' moments, the band-in after a cut (DTLA 67–79, WORST PART bridge 2, Hey! double chorus).

**Avoid.** More than a few bars at a time, or twice in a row: it stops meaning anything.

| Role | Does | Slot | Wild (0.2) | Crazy (0.6) | Strobe (1) |
|---|---|---|---|---|---|
| key | per focus, often dark | front | · | · | · |
| wash | stuttering | accent | 0.7 | 0.9 | 1 |
| back | stuttering, scattered | back | 0.8 | 1 | 1 |
| towers | scattered halves snapping on eighths | back | · | · | · |
| bars | strobing | accent | 0.7 | 1 | 1 |
| floor | pumping | accent | · | 0.8 | 1 |
| beams | ballyhoo, crazy | back | 0.9 | 1 | 1 |
| movers | random jumps | back | · | · | · |
| audience | flashes | front | · | · | · |
| blinders | top step | hit | · | · | · |
| strobe | top step | hit | · | · | 1 |
| house | off | front | · | · | · |

Steps: **Wild**: stutter and fast beams; **Crazy**: scattered eighths, beams on ballyhoo; **Strobe**: everything strobing

| Focus | Does |
|---|---|
| dark (opens here) | no front light at all: the look's back and beams only |
| silhouette | front off, back lifted so the band reads as shapes |
| ambient | key low (about 30%) on everyone |
| lead | key full on the lead point(s), the rest at ambient |
| all | key full on the whole band |

Under it: `stutter`/`chaos` on back, towers, wash from Wild; `beams`/`chaos` on beams from Wild; `strobe` on strobe, bars from Strobe; `drums`/`kick`/`floor` on floor from Crazy.

| Action | Energy | Weight | Any of | Picks from |
|---|---|---|---|---|
| hit | 0.2–0.6 | medium | back-stab, mover-pop, flash | back stab, drive tilt drop, fly in, mover pop |
| hit | 0.56–1 | heavy | flash, blast, blinder | blast, blinder chase, blinder hit, flash, lightning strike, ootb reveal … (11 in all) |
| fill | 0.2–0.52 | light | fill | call response, tilt ripple |
| fill | 0.48–0.76 | medium | fill | meteor, paparazzi, random strobe pops, sweep |
| fill | 0.72–1 | heavy | fill, strobe | blinder chase, bs strobe, chase eighths, dtla crazy chase, dtla jitter build, dtla strobe … (21 in all) |
| build | 0.2–0.52 | light | build, riser | drive tilt down, hey lift, strip fill, wall bands |
| build | 0.48–0.76 | medium | build, riser | beam rise, build, hir circle, sa tempo chase, spiral, staircase … (9 in all) |
| build | 0.72–1 | heavy | build, riser | dtla jitter build, fire wobble, fy strobe build, hir eighth build, ootb charge, rig build … (8 in all) |
| stop | 0.2–1 | light | stop-fx, drain | drain, drain and hold, lift off, strip drain |
| ending | 0.2–0.6 | light | fade, swell | bloom, cyc wave, dissolve, dtla chord swell, fire dying, fire red orange … (10 in all) |
| ending | 0.56–1 | heavy | final, blast | blast, blinder hit, ootb reveal, sa explode, stab, strobe burst … (8 in all) |

Hit strength by energy: 0.2→0.7, 1→1.
Include: chaos, strobe, stutter. Exclude: none.

### Riff Hammer <a id="riff-hammer"></a>

`looks/riff-hammer.json` · look

**Intent.** The riff made visible: a band of light on each beat by height, pumping with the low end.

**When.** Riff intros, turnarounds, tags (No One Knows, Out Of The Black intro, Seven Nation Army).

**Avoid.** Soft sections; anything without a hard riff.

| Role | Does | Slot | Pump (0.2) | Hammer (0.6) | Wall (1) |
|---|---|---|---|---|---|
| key | on, Front slot | front | 0.6 | 0.7 | 0.8 |
| wash | pumping with the bass | accent | · | · | · |
| back | bands of light by height on each beat | back | 0.6 | 0.85 | 1 |
| towers | falling or marching by row | back | · | · | · |
| bars | throb on the riff | accent | · | 0.7 | 1 |
| floor | kick punches | accent | 0.5 | 0.7 | 1 |
| beams | head-bang on the beat | back | · | 0.6 | 1 |
| movers | head-bang | back | · | · | · |
| audience | off | front | · | · | · |
| blinders | top step | hit | · | · | · |
| strobe | never | hit | · | · | · |
| house | off | front | · | · | · |

Steps: **Pump**: the riff on the back; **Hammer**: the riff everywhere; **Wall**: a wall of light on the riff

| Focus | Does |
|---|---|
| dark | no front light at all: the look's back and beams only |
| silhouette | front off, back lifted so the band reads as shapes |
| ambient | key low (about 30%) on everyone |
| lead | key full on the lead point(s), the rest at ambient |
| all (opens here) | key full on the whole band |

Under it: `riff`/`fall`/`march` on back, towers from Pump; `bass`/`pump` on wash, floor from Pump; `bass`/`breathe`/`swell-bass` on bars from Pump; `beams`/`drift` on beams from Pump.

| Action | Energy | Weight | Any of | Picks from |
|---|---|---|---|---|
| hit | 0.2–0.4 | light | glimmer, sparkle, radio, bloom | bar sparkle, bloom, colour sparkle, cyc wave, dark sparkle, dtla chord swell … (22 in all) |
| hit | 0.36–0.68 | medium | soft-bump, colour-bump, back-stab, mover-pop | back stab, colour bump, drive tilt drop, fly in, mover pop |
| hit | 0.64–1 | heavy | flash, blast, blinder | blast, blinder chase, blinder hit, flash, lightning strike, ootb reveal … (11 in all) |
| fill | 0.2–0.52 | light | fill | call response, tilt ripple |
| fill | 0.48–0.76 | medium | fill | meteor, paparazzi, random strobe pops, sweep |
| fill | 0.72–1 | heavy | fill, strobe | blinder chase, bs strobe, chase eighths, dtla crazy chase, dtla jitter build, dtla strobe … (21 in all) |
| build | 0.2–0.52 | light | build, riser | drive tilt down, hey lift, strip fill, wall bands |
| build | 0.48–0.76 | medium | build, riser | beam rise, build, hir circle, sa tempo chase, spiral, staircase … (9 in all) |
| build | 0.72–1 | heavy | build, riser | dtla jitter build, fire wobble, fy strobe build, hir eighth build, ootb charge, rig build … (8 in all) |
| stop | 0.2–1 | light | stop-fx, drain | drain, drain and hold, lift off, strip drain |
| ending | 0.2–0.6 | light | fade, swell | bloom, cyc wave, dissolve, dtla chord swell, fire dying, fire red orange … (10 in all) |
| ending | 0.56–1 | heavy | final, blast | blast, blinder hit, ootb reveal, sa explode, stab, strobe burst … (8 in all) |

Hit strength by energy: 0.2→0.5, 1→1.
Include: riff. Exclude: none.

### Still Picture <a id="still-picture"></a>

`looks/still-picture.json` · look

**Intent.** One state, nothing moves: the moment the music holds still, the light holds still.

**When.** A held chord, a pause, a 'blinder moment' after chaos, the bar before a verse starts (Drive To LA 1–4).

**Avoid.** Long sections: a still stage reads as a mistake after a few bars.

| Role | Does | Slot | Low (0.2) | Mid (0.6) | Full (1) |
|---|---|---|---|---|---|
| key | per focus | front | · | · | · |
| wash | held at the look's level, Back slot | accent | 0.2 | 0.5 | 1 |
| back | held | back | 0.3 | 0.6 | 1 |
| towers | held | back | · | · | · |
| bars | held | accent | · | 0.5 | 1 |
| floor | held | accent | · | · | · |
| beams | frozen where they are, or parked | back | · | · | 1 |
| movers | frozen | back | · | · | · |
| audience | off | front | · | · | · |
| blinders | never | hit | · | · | · |
| strobe | never | hit | · | · | · |
| house | off | front | · | · | · |

Steps: **Low**: a dim held picture; **Mid**: the picture at half; **Full**: the picture full

| Focus | Does |
|---|---|
| dark | no front light at all: the look's back and beams only |
| silhouette | front off, back lifted so the band reads as shapes |
| ambient | key low (about 30%) on everyone |
| lead | key full on the lead point(s), the rest at ambient |
| all (opens here) | key full on the whole band |

| Action | Energy | Weight | Any of | Picks from |
|---|---|---|---|---|
| hit | 0.2–0.6 | light | glimmer, bloom | bar sparkle, bloom, colour sparkle, cyc wave, dtla chord swell, dtla glow … (19 in all) |
| hit | 0.56–1 | medium | soft-bump, back-stab | back stab |
| fill | 0.2–1 | light | fill | call response, tilt ripple |
| build | 0.2–0.52 | light | build, riser | drive tilt down, hey lift, strip fill, wall bands |
| build | 0.48–0.76 | medium | build, riser | beam rise, build, hir circle, sa tempo chase, spiral, staircase … (9 in all) |
| build | 0.72–1 | heavy | build, riser | dtla jitter build, fire wobble, fy strobe build, hir eighth build, ootb charge, rig build … (8 in all) |
| stop | 0.2–1 | light | stop-fx, drain | drain, drain and hold, lift off, strip drain |
| ending | 0.2–0.6 | light | fade, swell | bloom, cyc wave, dissolve, dtla chord swell, fire dying, fire red orange … (10 in all) |
| ending | 0.56–1 | heavy | final, blast | blast, blinder hit, ootb reveal, sa explode, stab, strobe burst … (8 in all) |

Hit strength by energy: 0.2→0.2, 1→0.6.
Include: none. Exclude: chaos, strobe, chase.

### Tide <a id="tide"></a>

`looks/tide.json` · look

**Intent.** The sea: a soft wave rolling across the back and up it, sparkle on the bars, the floor lifting on the kick; deepens from a swell to a flood without changing what it is.

**When.** Ballads and wide, flowing sections: rolling verses, open choruses, bridges that breathe (Know Me, Not Too Much Longer, For You, Heart Isn't Ready; bridges in Berenstein, Hey!, She's American).

**Avoid.** Tight riffs and hard stops: the wave smears them.

| Role | Does | Slot | Swell (0.2) | Tide (0.6) | Flood (1) |
|---|---|---|---|---|---|
| key | on (Front slot), soft | front | 0.4 | 0.85 | 1 |
| wash | Back slot, low | accent | 0.25 | 0.4 | 0.9 |
| back | the tide: a wave across and up | back | 0.6 | 1 | 1 |
| towers | as back: the wave | back | · | · | · |
| bars | Accent slot, sparkling | accent | 0.3 | 0.8 | 1 |
| floor | kick lifts, from Tide | accent | · | 0.8 | 1 |
| beams | drifting, from Tide | back | · | 0.5 | 1 |
| movers | drifting | back | · | · | · |
| audience | off | front | · | · | · |
| blinders | never | hit | · | · | · |
| strobe | never | hit | · | · | · |
| house | off | front | · | · | · |

Steps: **Swell**: a slow swell on the back, the band softly lit; **Tide**: the wave across the whole back, the floor and beams with it; **Flood**: everything up and rolling

| Focus | Does |
|---|---|
| dark | no front light at all: the look's back and beams only |
| silhouette | front off, back lifted so the band reads as shapes |
| ambient | key low (about 30%) on everyone |
| lead | key full on the lead point(s), the rest at ambient |
| all (opens here) | key full on the whole band |

Under it: `wave`/`tide` on back, towers from Swell; `sparkle`/`glimmer`/`bars` on bars from Swell; `drums`/`kick`/`floor` on floor from Tide; `beams`/`drift` on beams from Tide.

| Action | Energy | Weight | Any of | Picks from |
|---|---|---|---|---|
| hit | 0.2–0.48 | light | glimmer, sparkle, radio, bloom | bar sparkle, bloom, colour sparkle, cyc wave, dark sparkle, dtla chord swell … (22 in all) |
| hit | 0.44–0.76 | medium | soft-bump, colour-bump, back-stab, mover-pop | back stab, colour bump, drive tilt drop, fly in, mover pop |
| hit | 0.72–1 | heavy | flash, blast, blinder | blast, blinder chase, blinder hit, flash, lightning strike, ootb reveal … (11 in all) |
| fill | 0.2–0.52 | light | fill | call response, tilt ripple |
| fill | 0.48–0.76 | medium | fill | meteor, paparazzi, random strobe pops, sweep |
| fill | 0.72–1 | heavy | fill, strobe | blinder chase, bs strobe, chase eighths, dtla crazy chase, dtla jitter build, dtla strobe … (21 in all) |
| build | 0.2–0.52 | light | build, riser | drive tilt down, hey lift, strip fill, wall bands |
| build | 0.48–0.76 | medium | build, riser | beam rise, build, hir circle, sa tempo chase, spiral, staircase … (9 in all) |
| build | 0.72–1 | heavy | build, riser | dtla jitter build, fire wobble, fy strobe build, hir eighth build, ootb charge, rig build … (8 in all) |
| stop | 0.2–1 | light | stop-fx, drain | drain, drain and hold, lift off, strip drain |
| ending | 0.2–0.6 | light | fade, swell | bloom, cyc wave, dissolve, dtla chord swell, fire dying, fire red orange … (10 in all) |
| ending | 0.56–1 | heavy | final, blast | blast, blinder hit, ootb reveal, sa explode, stab, strobe burst … (8 in all) |

Hit strength by energy: 0.2→0.25, 1→0.7.
Include: wave. Exclude: chaos, strobe.

### Walk-in <a id="walk-in"></a>

`looks/walk-in.json` · hold

**Intent.** The room before the show: the washes warm at a third, breathing slowly; house up.

**When.** Count-ins, changeovers, the start and end of the night; mid-song for a true stop (DTLA 1–28 is a Black Out).

**Avoid.** Use Stop for a band stop mid-song; it dims rather than blacks out.

| Role | Does | Slot | Walk-in (0) |
|---|---|---|---|
| key | per the hold | front | · |
| wash | per the hold | accent | 0.35 |
| back | per the hold | back | 0.25 |

Steps: **Walk-in**: warm wash at 35%, breathing

| Focus | Does |
|---|---|
| dark (opens here) | no front light at all: the look's back and beams only |
| silhouette | front off, back lifted so the band reads as shapes |
| ambient | key low (about 30%) on everyone |
| lead | key full on the lead point(s), the rest at ambient |
| all | key full on the whole band |

Under it: `breathe` on wash from Walk-in.

Hit strength by energy: 0→0.

## Generic actions (wired)

`actions/<action>.json`: what each live action plays in a look that has no palette of its own for it, or whose palette finds nothing on the desk. Resolved look → user (`<data dir>/studio/lighting/actions/`) → factory; see the guide's "The generic actions".

| Action | Name | Energy | Weight | Tags (any of) | Else plays | Timing | About |
|---|---|---|---|---|---|---|---|
| hit | **Generic Hit** | 0–0.4 | light | soft-bump, colour-bump, glimmer | soft bump, colour bump | decay 0.5 beats | A sharp bump on the beat falling straight back to the look in half a beat (84% of the recital's hits): a soft or colour bump low, a back stab or mover pop in the middle, a flash or full-rig stab at the top. Colour bumps take the look's preset. |
| | | 0.36–0.72 | medium | back-stab, mover-pop, colour-bump | back stab, mover pop, colour bump | | |
| | | 0.68–1 | heavy | flash, stab, blast | flash, stab, blast | | |
| fill | **Generic Fill** | 0–0.45 | medium | comet, meteor, converge | meteor | 1 bars | A drum-fill roll across the groups for a bar, held as long as the button: a comet low, a band falling every beat or a chase at eighths in the middle, a stutter or strobing chase at the top. |
| | | 0.4–0.75 | heavy | fall, chase | beat fall, chase eighths | | |
| | | 0.7–1 | heavy | stutter, strobe | stutter, strobe chase | | |
| build | **Generic Build** | 0–0.45 | medium | riser, climb | beam rise, staircase | 2 bars | A riser over two bars (the recital's usual length): beams rising and a staircase climbing low, the rig filling up or surging in the middle, a strobing riser at the top; letting go into the next look. |
| | | 0.4–0.75 | heavy | riser, fill-up | rig build, surge | | |
| | | 0.7–1 | heavy | strobe, riser | strobe riser | | |
| stop-groove | **Generic Stop Groove** | all | — | — | (freezes the look) | ring 2 beats, settle 0.25 | The band stops and the chord rings: what plays freezes where it is (effects paused) and rings down over the ring time; letting go resumes the look. No effect of its own: it holds the look's. |
| stop | **Generic Stop** | 0–1 | heavy | hit-stop, cut | hit stop | settle 0.25 | A hit-stop on the cue: everything cut dead, each group's top row held as the accent, then the stage settles at a quarter until the band comes back (the recital's stops sat at about 30% of the song's level between full flashes on the stabs; most came back on a flash: press Hit). |
| ending | **Generic Ending** | 0–0.55 | light | ring-out, fade | ring out, dissolve | ring 12 beats | The end of the song: held, the rig rings out or dissolves low, whites out at the top; let go, the final crash (a flash, then a blast) and the fade over twelve beats, as the recital's songs ended. Crash: flash, blast. |
| | | 0.5–1 | heavy | final, blast | white out | | |

## Colour presets (data)

| Preset | Back | Accent | Front | Hit | More | Variants | About |
|---|---|---|---|---|---|---|---|
| **Amber** `amber` | Amber | Gold | Warm White | Open White |  |  | amber and gold: riffs and turnarounds |
| **Cool** `cool` | Blue | Cyan | Cool White | Open White |  |  | blues and cyan, cool faces: verses and open bridges |
| **Night** `night` | Deep Blue | Amber | Warm White | Open White |  |  | cool back, warm accent: the city at night; Cinematic Hang's default |
| **Purple** `purple` | Purple | Lavender | Cool White | Open White |  |  | purple with lavender: lush and late |
| **Rainbow** `rainbow` | Magenta | Cyan | Open White | Gold | Red, Gold, Green, Cyan, Blue, Purple |  | every hue: party choruses; colour effects cycle through the extra slots |
| **Red** `red` | Deep Red | Red | Warm White | Open White |  |  | deep red and red: silhouettes, drama, rock |
| **Sea** `sea` | Turquoise | Green | Cool White | Open White |  |  | turquoise and green: water, calm or rough |
| **Song** `song` | Deep Blue | Amber | Warm White | Open White |  |  | the song's own preset: a look whose default is Song takes whatever preset the song (or its plan) names |
| **Warm** `warm` | Deep Amber | Gold | Warm White | Open White |  |  | amber and gold, warm faces: the default for driving looks |
| **White** `white` | Cool White | Open White | Open White | Open White |  |  | whites only: peaks, talking, strobes |

## Song colour presets (data)

| Preset | Back | Accent | Front | Hit | More | Variants | About |
|---|---|---|---|---|---|---|---|
| **Berenstein *(Berenstein)*** `berenstein` | Turquoise | Magenta | Cool White | Open White |  | Bridge: back Indigo; Down Chorus: accent Deep Blue, back Blue | a rock closer in turquoise, magenta and white |
| **Better Strangers *(Better Strangers)*** `better-strangers` | Deep Blue | Blue | Blue | Cyan | Indigo, Turquoise | Solo: accent Open White, hit Open White | blue all through, the band lit blue; white only in the solo |
| **Figure It Out *(Figure It Out)*** `figure-it-out` | Deep Red | Gold | Warm White | Open White |  | Solo: back Amber | gold over the album's red; white only in hits and the strobe |
| **Fire *(Fire)*** `fire` | Deep Red | Amber | Warm White | Gold | Red |  | flames: deep red, red, amber, gold; white only for the biggest hits |
| **For You *(For You)*** `for-you` | Amber | Pink | Warm White | Gold | Gold | Living Room: front Open White | a sunset: amber, gold and a romantic pink |
| **Heart Isn't Ready *(Heart Isn't Ready)*** `heart-isnt-ready` | Deep Blue | Purple | Red | Open White |  |  | the album art: deep blue behind dipping into purple, a harsh red in front |
| **Hey! *(Hey!)*** `hey` | Green | Gold | Warm White | Open White | Straw |  | greens and yellows, a sunny kalimba pop song |
| **Know Me *(Know Me (Extended))*** `know-me` | Purple | Lavender | Cool White | Open White | Indigo | Quiet: back Indigo | the finale in purple: indigo under it when quiet, lavender for the lift |
| **Nights Out *(DTLA Cinematic Intro)*** `nights-out` | Turquoise | Magenta | Cool White | Open White |  | Rainbow Road: accent Gold, back Green, front Open White | the artist's teal and hot pink, the pair DTLA and Drive To LA share |
| **No One Knows *(No One Knows)*** `no-one-knows` | Deep Blue | Amber | Warm White | Open White |  | Riff: accent Gold, back Amber | three worlds: deep blue verses, amber and gold riff, white hits |
| **Not Too Much Longer *(Not Too Much Longer (Live))*** `not-too-much-longer` | Turquoise | Green | Cool White | Open White | Deep Green |  | the sea: turquoise, green, deep green; cool white on the singer |
| **Out Of The Black *(Out Of The Black)*** `out-of-the-black` | Deep Red | Red | Cool White | Open White |  | Cold: accent Congo, back Deep Blue | red riffs, cold blue verses, white stabs out of the black |
| **Sad But True *(Sad But True)*** `sad-but-true` | Green | Deep Green | Cool White | Open White |  | Solo: accent Deep Amber, back Amber | green and black; orange for the solo and bridge |
| **Seven Nation Army *(Seven Nation Army)*** `seven-nation-army` | Red | Deep Red | Open White | Open White |  |  | red, white and black, Broadway dramatic |
| **She's American *(She's American)*** `shes-american` | Pink | Open White | Warm White | Open White | Lavender, Sky, Magenta | Bridge: back Lavender | the album art: the pink box around the white hallway, candy accents later |
| **Sleeptalker *(Sleeptalker)*** `sleeptalker` | Deep Red | Red | Gold | Open White |  | Chorus: accent Amber, back Gold | deep harsh red from behind; gold only in the choruses |
| **WORST PART OF YOU *(WORST PART OF YOU)*** `worst-part-of-you` | Magenta | Pink | Cool White | Open White | Lavender |  | the white hallway and the pink box; open white is the hits' colour |

## Effects (wired: kind, weight and tags select the busk's live FX)

The hit ladder, light to heavy (the names a look's hit bands pick from):

- **light**: bloom, cyc wave, dtla chord swell, dtla radio, glimmer, radio hit, soft bump, sparkle hit, white pop
- **medium**: back stab, bump, centre burst, colour bump, drive tilt drop, hey tag fall, hey verse hits, mover pop, negative flash, punch, wpoy subdrop
- **heavy**: blast, blinder hit, flash, lightning strike, ootb reveal, sa explode, stab, strobe burst

### hit

| Effect | Weight | Tags | Family | Plays as | Song | Portable | About |
|---|---|---|---|---|---|---|---|
| back stab | medium | stab, back-stab, back, silhouette-safe | one-shot | recipe |  | yes | the back and bars snapping up and straight back, the front untouched — a hit that keeps a silhouette a silhouette |
| blast | heavy | blast, white, all, final | one-shot | recipe |  | yes | every role at full white and falling away over two beats — the biggest hit, for the top of the energy fader and the ending |
| blinder hit | heavy | blinder, audience, blast, final | one-shot | recipe |  | yes | the blinders hitting the room white and fading over two beats — the downbeat of a last chorus, three hits at most |
| bloom | light | bloom, swell, chord, back | one-shot | recipe |  | yes | the back, bars and floor blooming up in a quarter beat and dying over three — a chord or a swell, never a stab |
| bump | medium | bump, wash | one-shot | recipe |  | yes | the wash snapping up and falling straight back — every charted hit, snares and stabs |
| centre burst | medium | burst, bars, centre-out | one-shot | recipe |  | yes | a burst of light leaving the centre of the bars for both ends and gone — hits and downbeats |
| colour bump | medium | colour-bump, colour, wash | one-shot | recipe |  | yes | the wash flushing hot for a moment and settling back to its colour — hits in a section that is already bright |
| cyc wave | light | bloom, swell, back, bars, cymbal | one-shot | recipe |  | yes | one swell of light rolling across the back wall and bars and gone — cymbal swells and section changes |
| drive tilt drop | medium | beams, tilt, drop, mover-pop | movement | per frame | Drive To LA | yes | the beams dropping from the top to the bottom in a single beat — a cut |
| dtla chord swell | light | bloom, chord, swell | one-shot | per frame | DTLA Cinematic Intro | yes | the light blooming in a quarter beat and dying over three — one chord of the leads, placed on it |
| dtla radio | light | radio, flicker, glimmer | intensity | per frame | DTLA Cinematic Intro | yes | the light breaking up like a radio signal through static, every fixture on its own pattern, twenty steps a second — the transmissions in the intro |
| flash | heavy | flash, white | one-shot | recipe |  | yes | the wash, back and bars flashing white and falling away over a beat — the everyday big hit, short of a blast |
| glimmer | light | glimmer, back, scatter | one-shot | recipe |  | yes | a few scattered lamps on the back glinting up a little and away over a beat — the lowest hit there is, for a hanging look at low energy |
| hey tag fall | medium | fall, towers, figure | intensity | per frame | Hey! | yes | the Tag's five hits stepping down all four towers in sync, one row a hit, the rest dark; with fill, the rows climb back up over the held chord — from Hey! |
| hey verse hits | medium | figure, towers, gold | intensity | per frame | Hey! | yes | the verse hits (beat 1, the a of 1, the and of 2) as gold snaps on the towers: outer pair, inner pair, then all four fading through the tie — from Hey! |
| lightning strike | heavy | flash, lightning, strike, white | one-shot | recipe |  | yes | two white flashes, a third, and a dim afterglow fading over a bar — a single strike on a break or a crash |
| mover pop | medium | mover-pop, beams, silhouette-safe | one-shot | recipe |  | yes | the beams popping bright and falling back over half a beat — a hit carried by the movers alone, for a stage that should stay put |
| negative flash | medium | negative, cut | one-shot | recipe |  | yes | the whole stage cut to black for an instant and straight back — accents on a full stage where a bump has nowhere to go |
| ootb reveal | heavy | blast, white, reveal | one-shot | recipe | Out Of The Black | yes | a white slam that decays into the look over three beats — the first hit out of the black |
| punch | medium | punch, bump, white, wash, back | one-shot | recipe |  | yes | the key, washes, back and bars snapping near full with white in them and falling away over a beat and a half — the everyday hit that reads, short of a blast |
| radio hit | light | radio, flicker, glimmer, scatter | one-shot | recipe |  | yes | the back and wash breaking up like a radio signal for a beat, every lamp on its own pattern — a transmission, a glitch, a quiet accent |
| sa explode | heavy | blast, white, centre-out | one-shot | per frame | She's American | yes | a white burst blowing outward from the centre over a beat and settling into the look — the song starting |
| soft bump | light | bump, soft-bump, wash, back | one-shot | recipe |  | yes | the wash and back lifting a third and settling back over half a beat — a hit at low and middle energy, felt more than seen |
| sparkle hit | light | sparkle, glimmer, white, scatter | one-shot | recipe |  | yes | a scatter of lamps flicking white across the back and wash and gone within a beat — a light hit that reads as texture, not a bump |
| stab | heavy | stab, all, blast | one-shot | recipe |  | yes | the whole stage jumping up for an eighth and straight back — accents on a stop or a stab |
| strobe burst | heavy | strobe, blast, drop | one-shot | recipe |  | yes | everything strobing hard for one bar, then stopping — the drop, twice a song at most |
| white pop | light | flash, white, colour | colour | recipe |  | yes | a brief white flash through whatever colour the wash is in, once a bar — choruses, the cheapest accent there is |
| wpoy subdrop | medium | beams, drop, subdrop | movement | per frame | WORST PART OF YOU | yes | the beams falling from high over the room down to the stage over the clip, fanning in — a sub drop |

### fill

| Effect | Weight | Tags | Family | Plays as | Song | Portable | About |
|---|---|---|---|---|---|---|---|
| blinder chase | heavy | blinder, audience, strobe, chase | intensity | recipe |  | yes | the blinders alternating odds and evens at eighths, white — drops, a few bars at most |
| bs strobe | heavy | strobe, white | intensity | per frame | Better Strangers | yes | white strobe on the eighths locked to the beat, each flash longer on a drum hit — the one white moment of a blue song |
| call response | light | call-response, sides, answer | intensity | per frame |  | yes | the two sides of each group answering each other every two bars, crossing over a beat — a call and response between instruments, a riff and its answer |
| chase eighths | heavy | chase, eighths | intensity | recipe |  | yes | the chase at twice the pace, a point of light crossing every half bar — last choruses and drops |
| dtla crazy chase | heavy | chaos, eighths, clap | colour | per frame | DTLA Cinematic Intro | yes | every eighth a scattered half of the lamps snaps on, the rest punched down, the claps whitening the top — a band coming in |
| dtla strobe | heavy | strobe, white | intensity | per frame | DTLA Cinematic Intro | yes | a hard white strobe on the sixteenths, every fixture together — the band in for the first time |
| figure strobe | heavy | strobe, white, sixteenths | intensity | per frame | Figure It Out | yes | white strobe flashes on the outro riff's sixteenths, each hit on a different quarter of the fixtures — Band IN going crazy, in time |
| hey fill | heavy | strobe, climb, sixteenths | intensity | per frame | Hey! | yes | the towers strobing in sixteenths and climbing bottom to top over two beats — the drum fill |
| hey stutter | heavy | stutter, sixteenths | intensity | per frame | Hey! | yes | the whole stage stuttering bright in sixteenths, each fixture on or off by a fixed scatter, three in four on — from Hey! |
| meteor | medium | bars, comet, meteor | strip | recipe |  | yes | comets falling through the bars from scattered places every half bar — drops and last choruses |
| paparazzi | medium | blinder, audience, camera, sparkle | intensity | recipe |  | yes | blinders popping one at a time like camera flashes — bows, walk-ons and last choruses |
| random strobe | heavy | strobe, chaos | intensity | recipe |  | yes | single lights flashing in a scattered order, chaos rather than a machine — drops and last choruses |
| random strobe pops | medium | strobe, beam, sparkle | beam | recipe |  | yes | single beams bursting into strobe for a moment in a scattered order — drops, sparse enough to stay a surprise |
| sbt strobe | heavy | strobe, white | intensity | per frame | Sad But True | yes | a white strobe locked to the beat (sixteenths by default), 40 ms flashes — big strobing that stays in time with a moving tempo |
| strip strobe | heavy | bars, strobe | strip | recipe |  | yes | the whole strip flashing at eighths in whatever colour it was — peaks only, a few bars |
| strobe | heavy | strobe | intensity | recipe |  | yes | the wash flashing hard on and off at eighths — peaks only, a few bars at a time |
| strobe chase | heavy | strobe, chase | beam | recipe |  | yes | a strobing beam travelling along the rig once a bar, the rest steady — last choruses |
| stutter | heavy | stutter, sixteenths, chaos | intensity | per frame |  | yes | a crazy stutter: sixteenths, each fixture dropping its own steps, everything landing together on the beat — a fill, or a bridge that goes crazy |
| sweep | medium | fill, sweep, white, chase | strip | per frame |  | yes | a white band sweeping the rig from stage left to right every bar, the look dimmed under it while it passes — fills between phrases, held as long as the fill is |
| tilt ripple | light | beams, ripple, pickup, mover-pop | one-shot | recipe |  | yes | one nod running along the line of beams and gone — fills and pickups |
| wall rain heavy | heavy | matrix, rain | matrix | recipe |  | yes | the same rain twice as fast with more columns and a shorter tail — a downpour, for a drop or a breakdown's last bar |

### build

| Effect | Weight | Tags | Family | Plays as | Song | Portable | About |
|---|---|---|---|---|---|---|---|
| beam rise | medium | beams, riser | movement | per frame |  | yes | a build: the beams rising from the floor to the back of the room over the clip, opening out and shaking faster as they climb — into a chorus |
| build | medium | riser, fill-up | intensity | recipe |  | yes | the wash filling one light at a time over two bars, then resetting — pre-choruses and risers |
| drive tilt down | light | beams, tilt | movement | per frame | Drive To LA | yes | the beams sinking slowly from high to low over the clip — a pre-chorus |
| dtla jitter build | heavy | strobe, riser, white | one-shot | per frame | DTLA Cinematic Intro | yes | white flashes on the eighths doubling to sixteenths and thirty-seconds until they read as solid — the run into a still moment |
| fire wobble | heavy | wobble, stutter, strobe, cut | intensity | per frame | Fire | yes | a still look that turns wobbly, then stuttery, then a strobe over eight beats — a band cut under one held guitar note |
| fy strobe build | heavy | strobe, riser | intensity | per frame | For You | yes | a strobe that speeds up from quarters to thirty-seconds over the clip, whitening as it goes — the build into the bridge |
| hey lift | light | riser, lift | one-shot | recipe | Hey! | yes | from a tenth to the look over one bar, steepening at the end — a one-bar lift |
| hir circle | medium | circle, bars, floor, riser | intensity | per frame | Heart Isn't Ready | yes | a head of light running in a circle round the stage through the wall and floor bars, speeding up over the clip — from Heart Isn't Ready |
| hir eighth build | heavy | riser, eighths, strobe | intensity | per frame | Heart Isn't Ready | yes | flashing on the eighths, then speeding up and jittering until it reads as solid — the build into the solo |
| ootb charge | heavy | riser, charge | one-shot | recipe | Out Of The Black | yes | from almost black to the look over eight bars, steepening at the end — the build before a reveal |
| rig build | heavy | riser, fill-up, all | intensity | recipe |  | yes | every layer of the rig filling light by light over four bars, then resetting — the riser into a last chorus |
| sa tempo chase | medium | chase, riser | intensity | per frame | She's American | yes | a bright band running across the rig once a beat while everything rises from a glow to full over the clip — a speeding-up instrumental |
| spiral | medium | beams, riser, spiral | movement | recipe |  | yes | beams spiralling out from the focus in widening rings, then snapping back — pre-choruses and builds |
| strip fill | light | bars, fill-up, riser | one-shot | recipe |  | yes | the bars filling from one end over a bar and staying full — the top of a section or a riser |
| strobe riser | heavy | strobe, riser | one-shot | recipe |  | yes | the beams' strobe climbing from nothing to full over eight bars and holding — under a riser, ended by the drop |
| surge | medium | riser, surge | one-shot | recipe |  | yes | from near black to the look over two bars, steepening at the end — the fill into a chorus, a tag or the outro |
| tilt dim | medium | beams, riser | movement | recipe |  | yes | beams lit as they rise and dark as they fall, so light only ever climbs — builds and pre-choruses |
| wall bands | light | matrix, riser | matrix | recipe |  | yes | three horizontal bands scrolling up the wash — a slow riser under a pre-chorus |
| white climb | medium | build, riser, white-climb, white | intensity | per frame |  | yes | the stage pulsing on the beat and the eighth, climbing toward white as the build is pushed — a build that grows as long as it's held |
| wpoy eighths | heavy | riser, eighths | intensity | per frame | WORST PART OF YOU | yes | an eighth-note build: a hit on every eighth, each brighter than the last over the clip, the gaps dark — from WORST PART OF YOU |

### stop

| Effect | Weight | Tags | Family | Plays as | Song | Portable | About |
|---|---|---|---|---|---|---|---|
| drain and hold | light | drain, stop-fx | one-shot | recipe |  | yes | the wash going out light by light over a bar and staying dark — the end of a section, a breakdown arriving |
| hit stop | heavy | hit-stop, cut, stop-fx | one-shot | per frame |  | yes | everything cut dead on the cue, each group's top row left glowing as the held accent — a band hit-stop, the generic Stop |
| strip drain | light | bars, drain, stop-fx | one-shot | recipe |  | yes | the bars emptying from one end over a bar and staying dark — the end of a section |

### ending

| Effect | Weight | Tags | Family | Plays as | Song | Portable | About |
|---|---|---|---|---|---|---|---|
| dissolve | light | fade, bars, outro | one-shot | recipe |  | yes | the bars' pixels dropping out one by one in a scattered order over two bars and staying dark — outros |
| fire dying | light | fade, fire, outro | one-shot | per frame | Fire | yes | a fire slowly dying out: from the look to black over the clip, guttering harder as it goes, the high lamps first — from Fire |
| lift off | light | beams, fade, stop-fx | one-shot | recipe |  | yes | the beams lifting off the stage and fading out as they rise, staying gone — the end of a section |
| ring out | light | fade, ring-out, outro | one-shot | per frame |  | yes | the last chord ringing out: the look fading to black over the clip, the low lamps last, a slow shimmer in it — the end of a song |
| white out | heavy | final, white, blast | one-shot | recipe |  | yes | the whole stage to full white for a bar, then released — the last hit of the song, once |
| wpoy blinding | heavy | final, blast, white | one-shot | per frame | WORST PART OF YOU | yes | everything at full on the last hit, held a beat, then falling slowly to black — from WORST PART OF YOU |

### transition

| Effect | Weight | Tags | Family | Plays as | Song | Portable | About |
|---|---|---|---|---|---|---|---|
| colour wipe | medium | colour, wipe, section-change | one-shot | recipe |  | yes | the hot colour sweeping across the wash over a bar and staying — a section change that wants to be seen arriving |
| fill and hold | medium | fill-up, swell, section-change | one-shot | recipe |  | yes | the wash filling light by light over a bar and staying full — a chorus that arrives rather than cuts |
| fly in | medium | beams, landing, mover-pop | one-shot | recipe |  | yes | the beams dropping from high and dim onto their focus at full over a bar — a chorus landing |
| open out | medium | fill-up, centre-out, section-change | intensity | recipe |  | yes | the wash filling from the centre to both edges over two bars — a chorus arriving, symmetric rigs |
| tri wipe | medium | colour, wipe, section-change | one-shot | recipe |  | yes | the hot colour sweeping along the bars with the deep colour behind it and dark behind that — a section change |

### move

| Effect | Weight | Tags | Family | Plays as | Song | Portable | About |
|---|---|---|---|---|---|---|---|
| audience sweep | medium | beams, audience, outro | movement | recipe |  | yes | the beams grazing slowly across the crowd and back over four bars — last choruses and outros |
| ballyhoo | heavy | beams, chorus, chaos | movement | recipe |  | yes | beams roaming the room in a loop that never quite repeats — choruses and last choruses |
| beam drift | light | beams, drift | movement | per frame |  | yes | each beam on a slow wide ellipse a quarter-cycle after the next, a few bars a cycle — the room gently in motion under a dark look |
| ber searchlights | light | beams, searchlight, open | movement | per frame | Berenstein | yes | the beams searching the room in long slow arcs, outer pair against inner pair, hanging at each end — from Berenstein |
| can can | heavy | beams, beat, chorus | movement | recipe |  | yes | beams kicking left and right on the beat while they rise and fall, odds against evens — last choruses |
| circle | light | beams, circle, verse | movement | recipe |  | yes | every beam drawing a slow, wide circle round its focus over four bars — verses, motion that is not an effect |
| circle breathe | light | beams, circle, verse | movement | recipe |  | yes | a slow circle that dims on the far side of the arc, so the beams seem to go away and come back — verses |
| circle tight | medium | beams, circle, chorus | movement | recipe |  | yes | a small quick circle round the focus every two bars — choruses, busier than circle |
| counter circle | medium | beams, circle, chorus | movement | recipe |  | yes | the two halves of the rig circling opposite ways so the beams meet and part over four bars — choruses and outros |
| cross | medium | beams, cross, chorus | movement | recipe |  | yes | odd beams swinging one way as even beams swing the other, crossing every two bars — choruses |
| drive diagonal eight | light | beams, figure-eight | movement | per frame | Drive To LA | yes | the beams crossing on the diagonals in a lazy, mirrored figure eight, two bars a cycle — a pre-chorus |
| drum ring | medium | beams, drums, circle | movement | recipe |  | yes | beams circling a metre round the drummer, spread so they chase each other round the kit every two bars — drum breaks |
| figure eight | light | beams, figure-eight | movement | recipe |  | yes | every beam tracing a figure of eight over four bars — verses and bridges, lazier than a circle |
| fire dragons | heavy | beams, circle, pairs | movement | per frame | Fire | yes | the beams circling wide in two pairs turning against each other, a circle every two bars — two dragons dancing over the room |
| floor eight | light | beams, figure-eight, floor | movement | recipe |  | yes | every beam tracing a three metre figure of eight on the floor over four bars — bridges, the eight in the room |
| fly out | medium | beams, fan | movement | recipe |  | yes | beams rising and opening wide together, then settling back, over four bars — choruses and outros |
| fy beam sweep | light | beams, sweep | movement | per frame | For You | yes | the beams swinging across the stage on every two-bar chord change, one way then back, eased — from For You |
| fy drift | light | beams, drift, ellipse | movement | per frame | For You | yes | each beam on a slow wide ellipse a quarter-cycle after the next — floaty, never a jerk |
| head bang | heavy | beams, beat, drop | movement | recipe |  | yes | beams snapping up and falling back, odds against evens, once a bar — heavy choruses and drops |
| hey crazy beams | heavy | beams, chaos | movement | per frame | Hey! | yes | the four beams on wide figures a quarter-bar apart, crossing and scissoring; every two bars they slam onto the aim on the downbeat and fly apart — from Hey! |
| hey sway | light | beams, sway | movement | recipe | Hey! | yes | the beams drifting a metre and a half side to side over eight bars, pairs against each other — subtle verse movement |
| knowme orbit | medium | beams, circle, kick | movement | per frame | Know Me | yes | the four beams circling the room together a quarter turn apart, a circle a bar, dipping on every kick — from Know Me |
| nod | light | beams, beat | movement | recipe |  | yes | every beam dipping and lifting a little every half bar — choruses, the rig nodding along |
| ntml wolves | heavy | beams, pairs, chaos | movement | per frame | Not Too Much Longer | yes | two packs of beams circling and lunging at each other on every other beat, mirrored — the two wolves |
| ootb converge | medium | beams, converge, lead | movement | per frame | Out Of The Black | yes | every two bars the beams flung out to their own side of the stage and pulled back to their aim over three beats — a crown closing over the singer in a chorus |
| ootb fan | medium | beams, fan, symmetric | movement | per frame | Out Of The Black | yes | the beams fanning open to the walls and shutting on their aim, mirrored about the centre, two bars a cycle, the outer heads furthest — the chorus beams |
| ootb searchlights | light | beams, searchlight | movement | recipe | Out Of The Black | yes | the beams sweeping six metres side to side across the room over four bars, half against the other half — searchlights for a riff or a bridge |
| pan dim | medium | beams, sweep | movement | recipe |  | yes | beams lit as they sweep one way and dark on the way back, so light only ever travels one direction — choruses |
| pan fan | medium | beams, fan, symmetric | movement | recipe |  | yes | the beams fanning apart from the centre and closing again every two bars — choruses, symmetric rigs |
| pan sweep | medium | beams, sweep | movement | recipe |  | yes | all the beams sweeping one way together and snapping back every two bars — choruses, one wall of light moving |
| pan wave | medium | beams, wave | movement | recipe |  | yes | beams swinging side to side in sequence so a wave rolls along the truss every two bars — pre-choruses |
| random jump | heavy | beams, chaos | movement | recipe |  | yes | beams snapping to new positions one at a time in a scattered order — drops and breakdowns |
| room circle | light | beams, circle | movement | recipe |  | yes | every beam drawing a two metre circle on the floor round its aim over four bars, the same size at any venue — verses |
| scissor | medium | beams, cross | movement | recipe |  | yes | odd beams tilting up as even beams tilt down while a pan wave rolls along the truss every two bars — choruses, blades crossing |
| sleeptalker swing | medium | beams, swing, threes | movement | per frame | Sleeptalker | yes | the beams swinging like a pendulum once every three beats, mirrored about the centre, dipping on the snare — the outro's waltz-heavy swing |
| sna crowd | light | beams, audience | movement | per frame | Seven Nation Army | yes | each beam on its own slow path across the audience, never two together, settling on people — a sing-along moment |
| square path | medium | beams, box | movement | recipe |  | yes | every beam tracing a box, corner to corner, every two bars — choruses that want a harder shape than a circle |
| sway | light | beams, sway, ballad | movement | recipe |  | yes | every beam swinging slowly side to side together over four bars — verses and ballads |
| tap ballyhoo | heavy | beams, tap, chaos | movement | recipe |  | yes | the ballyhoo on tap tempo — busking a set with no track running |
| tap circle | light | beams, circle, tap | movement | recipe |  | yes | the circle on tap tempo — busking a set with no track running |
| tilt bounce | heavy | beams, bounce, drop | movement | recipe |  | yes | beams dropping hard and bouncing back like a ball every half bar — drops and breakdowns |
| tilt fan | light | beams, fan | movement | recipe |  | yes | beams lifting from the centre outward and settling back over four bars — bridges and pre-choruses |
| tilt wave | medium | beams, wave | movement | recipe |  | yes | beams rising and falling in sequence so a wave rolls along the truss every two bars — pre-choruses and bridges |
| wall sweep | medium | beams, sweep | movement | recipe |  | yes | every beam sweeping a three metre line across its aim and back every two bars — choruses, a wall of beams that stays a wall |
| windmill | medium | beams, circle, chorus | movement | recipe |  | yes | circles spread round the rig so the beams turn like spokes of a wheel — choruses and outros |
| wpoy chaos | heavy | beams, chaos | movement | per frame | WORST PART OF YOU | yes | every beam jumping to a new place every beat, no two alike — movers going all over the place |

### continuous

| Effect | Weight | Tags | Family | Plays as | Song | Portable | About |
|---|---|---|---|---|---|---|---|
| alternate | light | pulse, odd-even, verse | intensity | recipe |  | yes | odds and evens trading places every half bar — verses that want a pulse without travel |
| back breathe | light | breathe, back, verse, ambient | intensity | recipe |  | yes | the back wall swelling gently over four bars under everything else — verses, felt not seen |
| bar sparkle | light | sparkle, bars, glimmer | strip | recipe |  | yes | single pixels lifting in a scattered order across the bars — pre-choruses and ballad choruses |
| bar tick | light | pulse, bars, beat | strip | recipe |  | yes | the bars lifting a little on every beat under the wash — verses that want a pulse without motion |
| bass swell | light | bass, breathe, swell-bass | intensity | per frame |  | yes | the groups breathing with the low end, lifted from a floor by the bass and kick (a swell on each downbeat until the show feeds it audio) — a heavy bass felt on the rig |
| beat fall | heavy | fall, beat, riff | intensity | per frame |  | yes | a bright band falling from the top of each group to the bottom on every beat, dark around it — riffs and fills that hammer down |
| beat pulse | medium | pulse, beat, chorus | intensity | recipe |  | yes | a short dip on every beat with the wash mostly up — choruses that want a click rather than a swell |
| ber backbeat | medium | drums, snare, backbeat, back | intensity | per frame | Berenstein | yes | the snare throwing the odd towers up on 2 and the even towers on 4, falling away over the beat — from Berenstein |
| bounce | light | wave, bridge | intensity | recipe |  | yes | a wave of light washing to the end of the rig and back every two bars — bridges, never jumps |
| breathe | light | breathe, ambient, verse | intensity | recipe |  | yes | the whole wash swelling slowly over four bars — verses and bridges, movement without being busy |
| candle | light | flicker, key, ballad, ambient | intensity | recipe |  | yes | the key light wavering slowly and slightly like a candle, never quite still — ballads and the quietest intros |
| chase | medium | chase, chorus | intensity | recipe |  | yes | one point of light travelling across the wash once a bar — choruses, any rig |
| cold chase | light | colour, cool, chase | colour | recipe |  | yes | sky, blue, lavender and cyan walking along the wash like ice over four bars — intros and cool bridges |
| colour ballyhoo | heavy | colour, chaos, party | colour | recipe |  | yes | every light snapping through the palette in a scattered order every two bars — party choruses |
| colour cycle | light | colour, drift, ambient | colour | recipe |  | yes | the whole wash drifting round the spectrum together over four bars — outros and ambient verses, over white or a pale look |
| colour fire | light | colour, fire, warm | colour | recipe |  | yes | an amber look guttering between red and orange, different everywhere — under a warm look in intros and bridges |
| colour sparkle | light | colour, sparkle, glimmer | colour | recipe |  | yes | single lights glinting to the hot colour on a deep base in a scattered order — pre-choruses and outros |
| colour stripes | medium | colour, stripes, chorus | colour | recipe |  | yes | the wash striped in pairs of each palette colour, the stripes swapping every two bars — choruses |
| comet | medium | bars, chase, comet | strip | recipe |  | yes | a bright head with a fading tail streaking along the bars once a bar — pre-choruses and choruses |
| dark chase | medium | chase, negative | intensity | recipe |  | yes | a dark hole travelling across a lit wash once a bar — choruses on a full stage, motion without more light |
| dark sparkle | light | sparkle, negative, texture | intensity | recipe |  | yes | single lights blinking out of a lit wash in a scattered order — full-stage choruses that want texture |
| defocus wave | light | beam, focus, texture | beam | recipe |  | yes | a soft patch travelling through a line of sharp gobos over four bars — bridges and outros |
| drain | light | drain, outro | intensity | recipe |  | yes | the wash emptying one light at a time over two bars, then resetting — ends of sections, outros |
| drive bridge pulse | medium | clap, pulse | intensity | per frame | Drive To LA | yes | a hit on each clap, dim and bright by turns, a glow between — a bridge |
| drive clap pulse | light | clap, pulse, eighths | intensity | per frame | Drive To LA | yes | a dim pulse on every eighth with the claps (2 and 4) standing out — a break or a quiet verse |
| drive eighth blink | medium | eighths, scatter | intensity | per frame | Drive To LA | yes | the lamps blinking on the eighths, a different scattered third each eighth, dark between — a down chorus |
| drive synth walker | medium | walker, eighths | intensity | per frame | Drive To LA | yes | one lamp lit at a time, stepping through the columns (down one, up the next) on every eighth — a synth line |
| drum follow | medium | drums, follow | intensity | per frame |  | yes | follows every played drum hit (ctx.hits): each hit lifts the look from a floor and falls over a beat — a groove that follows the drummer |
| dtla bass pump | medium | bass, pump, beat | intensity | per frame | DTLA Cinematic Intro | yes | a push on every beat that sags before the next — pulsing with the bass (as hard as the low end once the song is analysed) |
| dtla glow | light | glow, ember, glimmer, ambient | intensity | per frame | DTLA Cinematic Intro | yes | every lamp breathing on its own slow cycle, so the towers glow like embers rather than pulse together — the pads |
| dual scanner | medium | bars, comet, symmetric | strip | recipe |  | yes | two comets leaving the centre of the bars for both ends and coming back — choruses, symmetric |
| edge fade | light | breathe, ballad | intensity | recipe |  | yes | the wash dimming toward both edges and evening out again over four bars, the centre held — ballads, a light on the middle |
| figure call | medium | sides, call-response | intensity | per frame | Figure It Out | yes | the two halves of the towers answering each other every two bars, crossing over a beat — call and response, no drums |
| figure riff | heavy | riff, sixteenths | intensity | per frame | Figure It Out | yes | the chorus riff's two-bar rhythm as hits running across the towers, a sixteenth and a half each, the downbeats white — the hits at the choruses |
| fire embers | light | ember, glow, bars, kick | intensity | per frame | Fire | yes | embers along the bars, each cell glowing at its own slow rate, the kick blowing on them (the grid's 1 and 3 until the show feeds it hits) — from Fire |
| fire flames | medium | fire, flicker, towers | intensity | per frame | Fire | yes | each tower a flame licking up and down at its own rate, guttering at the top, breathing on the half bar — the fire on the towers |
| fire flicker | light | flicker, fire, warm | intensity | recipe |  | yes | the wash guttering like firelight, every fixture at its own rate — under an amber look in intros and bridges |
| fire red orange | light | colour, warm, fade | colour | recipe | Fire | yes | a slow fade of red oranges: red to amber and back over two bars, rolling across the selection — from Fire |
| focus breathe | light | beam, focus, texture | beam | recipe |  | yes | gobos drifting in and out of sharpness together over four bars — intros and bridges, texture rather than motion |
| fy breathe | light | breathe, wave | intensity | per frame | For You | yes | a slow swell from low to the look and back over two bars, drifting across the stage like a wave — from For You |
| fy colour fade | light | colour, fade | colour | recipe | For You | yes | the towers crossfading between amber and pink over four bars, in blocks a quarter apart — slow and flowy |
| fy embers | light | ember, sparkle, glimmer | intensity | per frame | For You | yes | low warm towers with lamps twinkling up to gold-white one at a time in a scattered order, soft in and out — from For You |
| fy snake | light | snake, towers, warm | intensity | per frame | For You | yes | a warm head of light gliding through the towers in a snake, up one and down the next, a long soft tail — floaty, never staccato |
| fy sweep | medium | sweep, downbeat | intensity | per frame | For You | yes | on every two-bar downbeat a bright front sweeps across the stage, alternating direction, settling behind it — the chord changes |
| glint | light | glint, sparkle, white | colour | per frame |  | yes | white glints popping out of the look lamp by lamp in a fixed scattered order, each lamp once a bar — a lift on a chorus without moving the look |
| gobo shake | medium | beam, gobo, texture | beam | recipe |  | yes | the gobo wheel jittering at the edge of its slot so the pattern shivers — drops and breakdowns |
| gobo step | light | beam, gobo, texture | beam | recipe |  | yes | odd and even beams trading between two gobos every two bars — bridges and intros that want texture |
| heartbeat | medium | pulse, tension | intensity | recipe |  | yes | two quick lifts and a rest every two bars — intros, breakdowns and anything tense |
| hey bounce | medium | beat, odd-even, towers | intensity | per frame | Hey! | yes | every beat the light kicks up the towers from the floor and lets go, odd and even towers trading beats, green and gold beats alternating — from Hey! |
| hey colour wave | medium | colour, wave, diagonal | colour | per frame | Hey! | yes | a diagonal colour wave bottom-left to top-right across the towers, green to yellow to white, full level — from Hey! |
| hey glint | light | glint, sparkle, glimmer, white | colour | per frame | Hey! | yes | white glints popping out of a green look cell by cell in a fixed scattered order, each cell once a bar — from Hey! |
| hey kalimba | light | ripple, eighths, bars | intensity | per frame | Hey! | yes | a soft ripple across the bars on the eighths, left to right, never far from the look — the kalimba |
| hir centre out | medium | centre-out, eighths | intensity | per frame | Heart Isn't Ready | yes | eighth-note bumps from the centre out: the top and bottom halves of the inner towers, then the outer — from Heart Isn't Ready |
| hir clock | light | tick, sides | intensity | per frame | Heart Isn't Ready | yes | the clock ticking: the far-left tower on one beat, the far-right on the next — from Heart Isn't Ready |
| hir diagonal | light | diagonal, wave, towers | intensity | per frame | Heart Isn't Ready | yes | a band of light moving diagonally from bottom left to top right across the towers; depth sets subtle or accentuated — from Heart Isn't Ready |
| hir one lamp | light | scatter, single, eighths | intensity | per frame | Heart Isn't Ready | yes | one tower lamp at a time, a new one every eighth in a fixed scattered order, the rest dark — from Heart Isn't Ready |
| hir purple dip | light | colour, drift | colour | recipe | Heart Isn't Ready | yes | deep blue dipping into purple and back over four bars, in blocks out of step — from Heart Isn't Ready |
| hir ripple | light | ripple, floor, wave | intensity | per frame | Heart Isn't Ready | yes | soft waves running along the floor, whitening at the crests — light rippling on the singer's face |
| hir snare | light | drums, snare, follow | intensity | per frame | Heart Isn't Ready | yes | the snare lifting the look a little and whitening it (the backbeat until live hits arrive) — from Heart Isn't Ready |
| hue rock | light | colour, drift, verse | colour | recipe |  | yes | the look leaning warmer then cooler around its own colour over four bars — verses, felt not seen |
| iris chase | medium | beam, iris, chase | beam | recipe |  | yes | a pinched iris travelling along the rig, each beam snapping open as the next closes, once a bar — choruses |
| iris pulse | medium | beam, iris, beat | beam | recipe |  | yes | every beam's iris pinching in and out together once a bar — choruses, a hit without touching the dimmer |
| kick floor | medium | drums, kick, floor, follow | intensity | per frame |  | yes | the floor punched up by every kick from a third of its look and whitened by every snare (on the grid until the show feeds it hits) — the drums, seen, on the stage edge |
| knowme wave | medium | wave, towers | intensity | per frame | Know Me | yes | a wave travelling across the towers and up them, able to start flat and grow over the clip — the build into the outro |
| lightning | medium | lightning, back, storm | intensity | recipe |  | yes | scattered white flashes on the back wall with long dark gaps, each strike falling away — intros and breakdowns |
| mirror chase in | medium | chase, symmetric, centre-in | intensity | recipe |  | yes | two points of light closing from both edges to the centre once a bar — pre-choruses, symmetric rigs |
| mirror chase out | medium | chase, symmetric, centre-out | intensity | recipe |  | yes | two points of light leaving the centre for both edges once a bar — choruses, symmetric rigs |
| nok bass floor | medium | bass, pump, floor | intensity | per frame | No One Knows | yes | a push on every beat from a glow, as hard as the bass's low end (ctx.audio.low) — a bass break |
| nok fall | heavy | fall, towers, beat | intensity | per frame | No One Knows | yes | a bright band falling from the top of the towers to the bottom on every beat, dark around it — a riff tag |
| ntml tide | light | wave, towers, kick | intensity | per frame | Not Too Much Longer | yes | a soft sea-foam swell rolling up every tower and across the four, one wave every few bars, the crest lifting on the kick — from Not Too Much Longer |
| offset breathe | light | breathe, wave, verse | intensity | recipe |  | yes | a slow swell rolling across the wash over two bars — verses, the stage breathing in sequence |
| ootb bass swell | light | bass, breathe, back | intensity | per frame | Out Of The Black | yes | the back wall breathing with the low end, lifted from a quarter of its look by the bass and kick (with the bar until the show feeds it audio) — the fuzz bass felt on the wall |
| ootb eclipse | light | negative, chase, ember | intensity | recipe | Out Of The Black | yes | a hole of darkness travelling across the selection once a bar, the rest at its look — a verse lit but uneasy |
| ootb floor split | medium | floor, centre-out, beat | intensity | per frame | Out Of The Black | yes | the floor splitting from the centre to both sides on every beat, a hard front and a soft tail — the chorus riff along the stage edge |
| ootb riff throb | medium | riff, throb, half-notes | intensity | recipe | Out Of The Black | yes | every half note a hard hit and a fast fall to a fifth — the riff's pulse on whatever it rides |
| ootb sparkle | light | glint, sparkle, glimmer, white | colour | per frame | Out Of The Black | yes | white glints popping out of the colour cell by cell in a fixed scattered order, each cell once a bar — the tower matrix in the last hook |
| ootb tower climb | medium | climb, towers, staircase | intensity | per frame | Out Of The Black | yes | a band of light climbing each tower, each a step behind the one to its left, a staircase across the back every two bars — the verses, tense and slow |
| ootb tower fall | heavy | fall, towers, gravity, riff | intensity | per frame | Out Of The Black | yes | on every beat the light hits the top of each tower and falls to the floor before the next — the chorus riff on the tower matrix |
| pair chase | medium | chase, chorus | intensity | recipe |  | yes | the chase in pairs, a wider point of light crossing the wash once a bar — choruses on a big wash |
| phaser chase | medium | chase, centre-out | intensity | per frame |  | yes | a soft-attack dimmer chase running out from the centre in two wings — choruses, any rig |
| pulse | medium | pulse, beat, chorus | intensity | recipe |  | yes | the whole wash swelling and settling together once a bar — choruses, the rig breathing with the beat |
| quarter chase | medium | chase, quarters | intensity | recipe |  | yes | every fourth light on in turn across the whole width, once a bar — driving choruses, keeps the stage covered |
| rainbow | medium | colour, rainbow, party | colour | recipe |  | yes | the spectrum laid along the wash and rolling across it over four bars — outros and party choruses |
| rainbow scroll | medium | colour, rainbow, bars, party | strip | recipe |  | yes | red, green and blue bands scrolling along the bars every two bars — party choruses and outros |
| ramp pulse | heavy | pulse, beat, drop, kick | intensity | recipe |  | yes | the wash snapping up on every beat and fading out before the next — drops and last choruses, a kick drum in light |
| rhythm sparkle | light | sparkle, rhythm, glimmer, figure | intensity | per frame |  | yes | a scattered few glinting on a rhythm (default beats 1, 2.5 and 4 of every bar), over the look — a track figure in a down chorus or an intro |
| rig chase | heavy | chase, all | intensity | recipe |  | yes | one point of light travelling across every layer of the rig every two bars — last choruses, the biggest chase there is |
| running sines | light | bars, wave | strip | recipe |  | yes | two soft bumps of light gliding along the bars every two bars — verses and outros |
| sa pump | medium | pump, beat, bass | intensity | per frame | She's American | yes | a push on every beat that sags before the next — the chorus pump (as hard as the low end once the song is analysed) |
| sa snaps | medium | snap, white, crack | colour | per frame | She's American | yes | a white crack at the top of each tower on every snap (2 and 4), draining down in half a beat — from She's American |
| sa staccato | medium | staccato, eighths | intensity | per frame | She's American | yes | the light chopped on every eighth, on for the front of it and dead after — a staccato bar |
| sa wash | light | wave, ambient | intensity | per frame | She's American | yes | a slow soft swell rolling sideways across the rig, two bars a pass, never to black — an ambient bar |
| saturation breathe | light | colour, drift | colour | recipe |  | yes | the look washing toward pastel and back to full colour over four bars — verses, felt not seen |
| saw wave | medium | wave | intensity | recipe |  | yes | a ramp of light sliding along the wash and snapping back every two bars — post-choruses, harder than wave |
| sbt riff | heavy | riff, weight, towers | intensity | per frame | Sad But True | yes | every beat lands like a weight: the towers hit full and sink, the top rows first and the low rows last — a slow heavy riff on the tower matrix |
| sbt storm | medium | lightning, storm, towers | intensity | per frame | Sad But True | yes | lightning in the towers: beat-locked white double flickers on one or two towers, a bar in two or so — an angry storm behind a silhouette |
| scanner | light | bars, comet | strip | recipe |  | yes | a comet running to the end of the bars and back, never jumping — verses and breakdowns |
| see saw | light | odd-even, verse | intensity | recipe |  | yes | odds rising as evens fall in a smooth see-saw once a bar — verses and bridges, gentler than alternate |
| shimmer | light | flicker, glimmer, ambient | intensity | recipe |  | yes | a tiny fast flicker across the wash like light on water — intros and ambient verses, barely there |
| sleeptalker ember | light | ember, glow, towers | intensity | per frame | Sleeptalker | yes | embers at the foot of the towers breathing over two bars, drifting tower to tower — light behind a silhouette, never on it |
| sleeptalker quarters | medium | quarters, pairs | intensity | per frame | Sleeptalker | yes | a pair of towers punching on every quarter, outer pair then inner, decaying between — the chorus's four on the floor on the tower matrix |
| sleeptalker three | medium | threes, climb, snare | intensity | per frame | Sleeptalker | yes | the outro's threes: the light climbing the towers on three kicks and the snare cracking them white, a cycle of three beats — for a riff that leaves 4/4 |
| sna march | medium | march, climb, towers | intensity | per frame | Seven Nation Army | yes | a band of light stepping up the towers one row on every quarter, bottom to top, a row a beat — the stomp of the march, on the tower matrix |
| sna stomp | heavy | stomp, sides, white, quarters | intensity | per frame | Seven Nation Army | yes | a white flash on every quarter, stage right on 1 and 3, stage left on 2 and 4, over red — the chorus going all out, in time |
| snake | light | chase, snake | intensity | recipe |  | yes | a single light running to the end of the wash and back every half bar — breakdowns and intros |
| snare crack | medium | drums, snare, white, crack | colour | per frame |  | yes | every snare cracks the lamps white from the top down, as hard as it was hit; a crash whitens all of them (the backbeat until the show feeds it hits) — the backbeat on the back |
| snare sparkle | light | sparkle, glimmer, snare | intensity | per frame |  | yes | sparkle: cells glinting on their own over a low glow, the snare whitening them — on bars and the floor under a quiet look |
| sparkle | light | sparkle, glimmer | intensity | recipe |  | yes | single lights twinkling across the wash in a scattered order — pre-choruses, outros and ballad choruses |
| split swap | medium | colour, split, sides | colour | recipe |  | yes | one half of the stage in each palette colour, the halves swapping every two bars — post-choruses and bridges |
| staircase | medium | climb, staircase, riser | intensity | per frame |  | yes | a band climbing each column, each a step behind the one to its stage right, a staircase across the rig every two bars — tense verses and slow builds |
| strip chase | medium | bars, chase | strip | recipe |  | yes | every fourth pixel lit and running along the bars once a bar — choruses, the pixel chase |
| strip twinkle | light | bars, sparkle, glimmer | strip | recipe |  | yes | single pixels winking out of a lit strip in a scattered order like stars — intros and ballads |
| strobe bed | medium | strobe, tension | beam | recipe |  | yes | a slow shutter strobe swelling in and fading out of the look every two bars — bridges that want tension without a flash |
| tap chase | medium | chase, tap | intensity | recipe |  | yes | the chase on tap tempo — busking a set with no track running |
| tap pulse | medium | pulse, tap | intensity | recipe |  | yes | the pulse on tap tempo — busking a set with no track running |
| tap two colour | medium | colour, tap | colour | recipe |  | yes | the two colour chase on tap tempo — busking a set with no track running |
| three colour chase | medium | colour, chase | colour | recipe |  | yes | three palette colours laid along the wash and walking across it every two bars — choruses |
| tide | light | wave, tide, kick, back | intensity | per frame |  | yes | a soft wave rolling across the groups by side and up them by height, one swell every few bars, the crest lifting on the kick — ballads and wide choruses |
| tv flicker | light | flicker, key, radio | intensity | recipe |  | yes | the key light flickering unevenly like a television on a face, every fixture at its own rate — intros and spoken sections |
| two colour chase | medium | colour, odd-even | colour | recipe |  | yes | the palette's two colours trading places on odds and evens once a bar — breakdowns and post-choruses |
| two colour fade | light | colour, fade | colour | recipe |  | yes | the whole wash crossfading between the palette's two colours every two bars — verses and bridges |
| wall rain | medium | matrix, rain | matrix | recipe |  | yes | drops falling down each column on its own offset — weather rather than a chase, and the one effect that reads as *down* on a tower wall |
| wall snake | medium | matrix, snake | matrix | recipe |  | yes | a head crawling a serpentine path across the wash with a fading tail — the matrix move, for a bridge or a breakdown that needs one thing happening |
| wall snake climb | medium | matrix, snake, climb | matrix | recipe |  | yes | the same snake weaving up the columns instead of across the rows — reads as a climb on a rig with height, as a slow chase on one without |
| wall snake fast | heavy | matrix, snake | matrix | recipe |  | yes | a short-tailed snake at a bar a lap — a last-chorus move, too busy for a verse |
| wall sparkle | light | matrix, sparkle, glimmer | matrix | recipe |  | yes | cells lighting at random across the wall and fading — a texture, not a move; safe under a verse |
| wall wipe | light | matrix, wipe | matrix | recipe |  | yes | one soft bar crossing the wash bottom to top — the simplest thing a wall can do that a row cannot |
| warm chase | light | colour, warm, chase | colour | recipe |  | yes | gold, amber, red and pink walking along the wash like a sunset over four bars — outros and warm bridges |
| warm cool split | light | colour, white, odd-even | colour | recipe |  | yes | warm and cool white trading on odds and evens every four bars — verses that want colour without colour |
| wave | light | wave | intensity | recipe |  | yes | a soft wave of light passing along the wash every two bars — pre-choruses and outros |
| wpoy halftime | light | halftime, towers | intensity | per frame | WORST PART OF YOU | yes | the towers changing slowly, halftime: one column at a time takes the light, a change every two beats — from WORST PART OF YOU |
| wpoy quarters | medium | quarters, towers | intensity | per frame | WORST PART OF YOU | yes | every quarter a hit from a floor, the towers taking turns across the stage, one a beat — from WORST PART OF YOU |
| wpoy radio | medium | radio, flicker, drums | intensity | per frame | WORST PART OF YOU | yes | a bad-radio flicker on every fixture, each kick and snare punching through it clean — the intro's radio drums |
| zoom pulse | medium | beam, zoom, beat | beam | recipe |  | yes | every beam opening and closing together once a bar — choruses, the beams breathing with the beat |
| zoom snap | heavy | beam, zoom, drop | beam | recipe |  | yes | beams snapping wide and closing slowly, odds against evens, once a bar — drops and heavy choruses |
| zoom wave | medium | beam, zoom, wave | beam | recipe |  | yes | beams opening and closing in sequence so a wave of width rolls along the rig every two bars — pre-choruses |

### Aliases

A song's old name for a library effect, kept so its sessions still play: the effect with that song's settings as defaults. Live palettes never pick an alias; new shows use the effect's own name.

| Alias | Is | Song |
|---|---|---|
| bs any | drum follow | Better Strangers |
| bs hits | drum follow | Better Strangers |
| bs kick | drum follow | Better Strangers |
| figure kick floor | kick floor | Figure It Out |
| figure snare crack | snare crack | Figure It Out |
| figure surge | surge | Figure It Out |
| fire kick floor | kick floor | Fire |
| fire rise | beam rise | Fire |
| knowme fade | ring out | Know Me |
| knowme kick floor | kick floor | Know Me |
| knowme rise | beam rise | Know Me |
| knowme sparkle | snare sparkle | Know Me |
| ntml foam | snare sparkle | Not Too Much Longer |
| ntml kick floor | kick floor | Not Too Much Longer |
| ntml ring out | ring out | Not Too Much Longer |
| ntml rise | beam rise | Not Too Much Longer |
| ntml stutter | stutter | Not Too Much Longer |
| ootb kick floor | kick floor | Out Of The Black |
| ootb snare crack | snare crack | Out Of The Black |
| sbt kick floor | kick floor | Sad But True |
| sbt snare crack | snare crack | Sad But True |
| sleeptalker surge | surge | Sleeptalker |
| sna kick floor | kick floor | Seven Nation Army |
| sna snare crack | snare crack | Seven Nation Army |
| wpoy kick floor | kick floor | WORST PART OF YOU |
| wpoy stutter | stutter | WORST PART OF YOU |

## Example venues (data)

| Venue | Has | Lacks | Strobe ceiling | About |
|---|---|---|---|---|
| **club rig** `club-rig` | back: Back Truss; beams: Moving Heads; blinders: Blinders; house: House; key: Front Pars; movers: Moving Heads; strobe: Strobe; wash: LED Wash | towers, bars, floor, audience | 8 Hz | a house rig: front pars, an LED wash, a back truss of pars, four moving heads, two blinders and a strobe |
| **outdoor rig** `outdoor-rig` | audience: Molefays; back: Upstage Batten; bars: Pixel Bars; beams: Beam Movers; blinders: Molefays; floor: Uplights; key: Front Spots; movers: Wash Movers, Beam Movers; strobe: Strobes; wash: Wash Movers | towers, house | 10 Hz | a festival stage: front spots, wash movers, an upstage batten, pixel bars, beam movers, molefays and strobes, uplights |
| **room138 mobile rig** `room138-mobile-rig` | back: Tower Lamps, Wall Bars; bars: Wall Bars; floor: RockStrips; key: Tree Faces; movers: Movers; towers: Tower Lamps; wash: Tree Colour | beams, audience, blinders, strobe, house | 10 Hz | four towers of six lamps upstage with a mover on each, two wall bars, four floor strips, two trees of pars at front of house |

## Plans (data, not yet wired)

- **DTLA Cinematic Intro** `plans/dtla-cinematic-intro.json` (preset nights-out): DTLA's opening as one look, an energy ramp and a focus change; the chord blooms and radio break-ups are intent cues (cues/dtla-cinematic-intro.json) — bars 1–28 → black-out, bars 29–50 → cinematic-hang, bars 51–54 → cinematic-hang, bars 55–58 → cinematic-hang, bars 59–65 → riff-hammer, bars 66–66 → black-out, bars 67–79 → peak-chaos, bars 80–82 → peak-chaos
- **Template rock song** `plans/template-rock-song.json` (preset warm): a verse/chorus rock song with a bridge and a big last chorus: the shape most songs have. Copy it, rename the sections to the song's regions, and change only what the song does differently. — Intro → riff-hammer, Verse 1 → groove-drive, Pre-Chorus → groove-drive, Chorus 1 → driving-chorus, Verse 2 → groove-drive, Chorus 2 → driving-chorus, Bridge → open-space, Chorus 3 → payoff-wash, Outro → ember-fade

## Intent cues (data, not yet wired)

- **DTLA Cinematic Intro** `cues/dtla-cinematic-intro.json`: the moments a plan can't say: each lead chord blooms on the floor and wall, each radio transmission breaks the light up — 10 cues: chord-35, chord-39, chord-43, chord-47, radio-34, radio-42, radio-46, radio-50, track-hits-49, hit-cell
- **Out Of The Black** `cues/out-of-the-black.json`: the song is built on stops: every stop a true blackout, every hit out of it a white stab. 55 stabs become one follow rule; stops, builds and the side/order moves are cues. — 16 cues: stabs, crash-stabs, stop-107.3, stop-137.2, stop-204.1, stop-212.1, stop-214.1, shaft-137, build-band-in, build-dropped, build-swell, reveal-11, tower-fall, converge, fan, end-slam
