# Ignition concepts

Each concept: what it is (spec), why it is that way (intent), and an example.
Back to [the guide](README.md). Status per piece is the guide's table.

## Venue vs show

**Spec.** A **venue** is a room with a rig in it: fixtures, their patch,
groups, positions, focus points (stage points), beam presets, the strobe
ceiling, and its *bindings* (which of its groups plays each role). A **show**
(a session's lighting, a plan, cue files, the library) names only roles, sides
and zones, stage points and library items. A session is paired with a venue
(`show.venue`) and copies nothing of it.

**Intent.** "Pair any session with any venue with minimal adjustments." The
same show plays the room138 mobile rig on Tuesday and a club rig on Friday;
the only work per venue is saying which of its groups plays each role.

**Example.** A cue says "stab the back in the Hit colour". On the room138
mobile rig, `back` is its Tower Lamps and Wall Bars; on a club rig it is the
Back Truss. The cue never changes. (Details: [venues.md](venues.md); the
pairing itself: `features/lighting/WIRING.md`, "A session and its venue".)

## Roles

**Spec.** The vocabulary (`library/roles.json`, listed in the
[reference](REFERENCE.md#roles)): **key** (faces), **wash**, **back**,
**towers**, **bars**, **floor**, **beams**, **movers**, **audience**,
**blinders**, **strobe**, **house**. Each maps to a profile role a venue binds
(`Key`, `Wash`, `Back`, `Towers`, `Blinders`, `Strobe`…). Each has a
fallback chain: towers → back; beams → movers → back; blinders → audience →
wash; strobe → wash → back (a dimmer flash, within the strobe ceiling).

**Intent.** Name light by its job on stage, so a show describes *what the
light does for the music*, and a venue decides *which lamps do it*.

**Example.** Cinematic Hang says "back hangs low, each lamp breathing"; it
never says "Tower Lamps".

## Sides, zones, order and stage points

**Spec** (data; the engine places by role today). A target can narrow a role:
`side` (`left`, `right`, `centre`, `mirrored`), `zone` (`upstage`,
`downstage`, `outer`, `inner`, `top`, `bottom`, `odd`, `even`), `order` (how a
run walks it: `left-to-right`, `centre-out`, `outside-in`, `bottom-to-top`,
`top-to-bottom`, `around`) and `except`. All of these come from the venue's
fixture positions, never from names. Stage **points** are the venue's focus
points (`Vocal`, `Drums`, `Audience`): a `lead` focus or a `move` aims at
them by name. Effects that need places read normalised fixture coordinates
among the fixtures they play on (wired: `f.side` −1..1 across from stage
right, `f.height` and `f.depth` 0..1, `f.rank` in order across,
`f.column`/`f.columns` and `f.row`/`f.rows` from stage right and from the
bottom), never metres, group names or lamp counts.

**Intent.** A "fall down the towers" or "stage right on 1 and 3" must read on
a rig with different heights, widths and counts.

**Example.** Out Of The Black's gravity is `target: {roles: [towers], order:
top-to-bottom}`; on a rig with no towers it falls back to the back, ordered by
height.

## Looks

**Spec.** A look (`library/looks/<id>.json`) is **colour-agnostic and named by
function**: what it is for (`intent`, `when`, `avoid`), what each role does
(`roles`), its **named energy steps** along the energy fader (each with a
picture and each role's level), its **focus** behaviour, which preset slot each
role takes its colour from (`colour_slots`), a **default colour preset**,
effects running under it (`continuous`, by tags and roles from a step on), and
its **live palettes**: for each action (hit, fill, build, stop, ending) bands
over energy, each picking effects of a weight by tags, plus `include`/`exclude`
tags and a hit-strength curve. A **hold** (Walk-in, Blue Out, Black Out) is a
look with one state, used between and inside songs, in place of the look. An
**overlay** (House / Talking) is one state laid *over* whatever plays at its
own `level` ([Talking](#talking)).

On the busk a look is a grid: its energy steps × the five focus steps, each
cell a recorded desk state; the energy fader tweens between the steps either
side (levels interpolate, colours and gobos switch at the midpoint).

**Intent.** Twelve functional looks plus holds cover every section of all 18
recital songs; what makes a song itself is its colour preset and its few
intent cues. A look named "Red Chorus" can't be used for a blue chorus;
"Driving Chorus" can.

**Example.** [Cinematic Hang](REFERENCE.md#cinematic-hang): Glow (at 0.2) ·
Bloom · Bright · Slam, the fader fading Glow to dark below it; back lamps
glowing on their own cycles from Glow;
hits are glimmers until 0.6, then soft bumps and colour bumps, a flash or blast
only at the very top.

### Energy

**Spec.** One big fader, 0 to 1, **is** the intensity of the look (the grand
master survives only as a small offset). The look's steps sit along it at
their `at`; from the first step up it tweens between them. **Below the first
step the whole look fades**: the first step's levels, its continuous effects
and its hits scale by `energy / first.at`, to dark at 0. Fader at 0 is dark;
nudging it up fades the first step in. So a look's steps never include a
black or off step: Black Out, Blue Out and Walk-in are **holds**, never energy
steps (the library test refuses a step that lights nothing or is named
Black/Off/Dark). Every library look's first step sits at 0.2 (its other
steps spread over 0.2 to 1), so every look fades from dark at 0; the library
test refuses a look whose first step is under 0.15. Its palettes' energy
bands and its hit-strength curve moved with its steps (e' = 0.2 + 0.8·e), so
each step picks the same band and strength it did when the steps started at
0: the first step picks each action's lowest band (a test holds it). A look
built by hand on the desk spaces its steps evenly from 0.2 to 1 too (one
step sits at 0.2), so it also fades in from dark; a saved look's steps keep
the places they were saved at. The
busk's Energy fader reads the step it is at, and below the first one the first
step and how much of it (`Glow 45%`). A plan's energy values mean the same:
`0` is dark, a ramp from 0 fades the look in.

**Intent.** The busker thinks in "bigger / smaller", not in levels per group;
one fader takes a look from nothing to its peak, and dark is a hold of its own,
not a place on a look.

### Focus

**Spec.** Dark · Silhouette · Ambient · Lead · All. Dark: no
front light. Silhouette: front off, back lifted. Ambient: key ~30%. Lead: key
full on the lead point(s) picked live, the rest ambient. All: the band lit.
A look says what each does for it and which it opens at; a look
can clip focus (Dramatic Silhouette refuses All unless overridden). Talking
is not a focus; it is a toggle of its own ([Talking](#talking)).

**Intent.** Who is seen is a separate decision from how big the moment is.

### Talking

**Spec.** A toggle of its own on the main page, next to Focus: a **backup lit
talking position**. On, the talking light (the House / Talking overlay: the
key full and white on the talking point, the audience and the house up) comes
up at its own fixed level (`level`, times its step's levels) over whatever is
playing, a look or a hold, **regardless of the Energy fader** (even at 0,
dark) **and of the focus**; moving either, or changing the look, lays it
back over the new stage. Off, its columns are given back and what plays is
driven again. The talking point is the venue's stage point named for talking
(`Talking`, `Talk Mic`), else its centre (`Centre`, `Center`), else the lead.
The key is the key groups whose fixtures light that point (every key group
when none do). Picking House / Talking on the Looks page is the same toggle.
Older files that name `talking` as a focus still read: a plan section's
`"focus": "talking"` turns the toggle on for that section (the look at its
own focus); the next section turns it off. A plan section whose look is
House / Talking is talking over the look before it.

**Intent.** Someone always has to talk: between songs, thank-yous, a
spoken outro. The band must be lit to talk whatever the song's look is doing,
even if the look is dark, without losing the look.

## Colour presets

**Spec.** A preset (`library/presets/<id>.json`) fills four **role slots**:
**Back** (the back and beams), **Accent** (wash, bars, floor), **Front** (key
and the room), **Hit** (what hits flash). `extra` adds colours for cycling
effects and accents; `variants` overrides slots for named sections ("Cold":
back Deep Blue, accent Congo). Colour names are the profile's colour palettes
(the reference test refuses others). A look's `default_preset` plays unless a
song, a plan section or the busker names another; `song` means "the song's
own".

**Intent.** Separate *what the light does* (the look) from *what colour it is*
(the preset), so 12 looks × 27 presets cover the recital, and a new song needs
a preset, not new looks. Slots by role keep palette discipline: a hit never
picks a random colour, it takes the Hit slot.

**Example.** "Nights Out" (DTLA and Drive To LA): back Turquoise, accent
Magenta, front Cool White, hit Open White, with a "Rainbow Road" variant (back
Green, accent Gold).

## Effects

**Spec.** An effect is a Luau file (`light-effect-library/library/*.luau`, or
the user folder): a recipe (step table), a phaser, or a per-frame function
with the clock, drum hits, sections and audio. Every library effect says
`kind`, `weight` and `tags`:

| Kind | What a press does with it |
|---|---|
| `hit` | a one-shot accent (Hit) |
| `fill` | held through a drum fill or a big moment (Fill) |
| `build` | grows to full over a fader or a length (Build) |
| `stop` | the one-time effect before the stage drops low (Stop) |
| `ending` | the ending: `final` crash hits or a `swell` (Ending) |
| `transition` | a one-shot that changes the section (wipes, fill-and-hold) |
| `move` | continuous movement (beams, movers) |
| `continuous` | continuous intensity or colour under a look |

`weight` is `light`, `medium` or `heavy`: how much it adds. `tags` are free
words a palette selects on (`glimmer`, `back`, `strobe`, `drums`,
`silhouette-safe`…). Optional: `song` (written for one show),
`not_portable` (why it only reads right on one rig) and `alias` (a song's old
name for a library effect: the effect with that song's settings as its
defaults, kept so the song's sessions still play; live palettes never pick an
alias, new shows name the effect itself).

**One effect per function.** When two effects do the same thing for two
songs, they are one effect named by what it does (`kick floor`, `snare
crack`, `beam rise`), with parameters for what differed; each song's old name
stays as an alias. The shared body is a module (`_kick-floor.luau`) the
effect and its aliases call: `return use("kick floor")({ song = "Fire", white
= 0.6, tint = 0, alias = "kick floor" })`.

**Intent.** Live buttons are *semantic*: Hit means "the right hit for this
look at this energy", found by tags, so new effects join the busk just by
being tagged, and a look can include or exclude by tag.

**Example.** `glimmer`: kind hit, weight light, tags glimmer/back/scatter; a
few scattered back lamps glinting up a quarter and away over a beat.

## Energy-relative hits

**Spec** (data). A look's hit palette has bands over energy: by default
0–0.35 **light** (glimmer, sparkle, radio, bloom), 0.3–0.7 **medium** (soft
bump, colour bump, back stab, mover pop), 0.65–1 **heavy** (flash, blast,
blinder). A look shifts them (Cinematic Hang stays light to 0.6). The strength
follows the look's `hit_strength` curve, peaks relative to the look's level,
widens lead → back → all as energy rises, takes the Accent slot low and the
Hit slot high, and is clipped by focus (never front light in silhouette). The
same applies to Fill, Stop and Ending.

**Intent.** "Hits are never always 100% everything." 298 of the recital's
Flash clips were full white on every fixture; 16 of 18 songs needed hits that
grow with the song.

**Example.** In DTLA's hang at Glow, Hit fires a glimmer; at Bright a soft
bump; at Slam a blast.

## The live actions

| Action | Press | Hold / slide | Intent |
|---|---|---|---|
| **Hit** | one accent from the look's hit palette | — | the drummer's accent, sized to the moment; quick successive hits vary |
| **Fill** | — | held: the fill effect runs; slide to lock | a drum fill or a big moment |
| **Build** | a build over a preset length, then auto | held: a 0–100% fader | a riser into the next section |
| **Stop Groove** | freeze: the last state held and ringing down | slide to lock | the band stops but the chord rings |
| **Stop** | a one-time stop effect, then the stage at 25% (not black) | — | a band stop; Black Out is its own button |
| **Ending** | tap: the whole ending | hold: swell; press again while holding: a `final` crash, chainable | the end of a song |

A look that says nothing for an action (or whose pick finds nothing on the
desk) plays the **generic action** instead: the user's, else the factory's
(README, "The generic actions"). So no key is ever empty.

The panel shows the **next FX** each action will fire (picked at random,
avoiding repeats, from its palette); ‹ › chooses another. **Latch / Let go**:
a slid action stays on until let go. One mouse works as well as multi-touch:
hold is momentary, slide locks, the controls sit in a fixed dock.

## Holds

Walk-in (the default on open: warm wash ~35%, breathing), Blue Out (bluest wash
~20% for changeovers), Black Out (every level out). A hold is a saved look of
that name, else made from the desk. They are used mid-song too: DTLA bars 1–28
are a Black Out.

## Masters

INT (a small global intensity offset), SIZE (FX size), SPD (FX speed), XF
(crossfade time). The Masters panel names any master off its default.

## Tempo

Tap and Downbeat pads set the beat and the bar; ½ and ×2 halve or double the
running effects' rate. Effects slaved to `Song` follow the song's tempo map;
`Tap` effects follow the tapped tempo. (A meter-aware clock for 7/4 and threes
is designed.)

## Live, Queued, Blind; GO and BACK

**Spec.** One badge cycles **Live** (presses change the room), **Queued**
(state changes wait for GO; realtime actions still act on the live look) and
**Blind** (the visualizer stops following the room; audition hits; the next
live hit is the last auditioned). GO fires what waits; BACK returns to the
previous look. Go mode (Immediate, Next-Beat) is a setting.

**Where it is.** The Console's badge (`cn-vbadge`) top right of the stage, and
on Ignition's other pages (Looks, FX, Rig, the show page) the same badge
(`ViewBadge`) top right of the feed, or in the status bar when the feed is
hidden. A tap only hints; a hold of `BADGE_HOLD_MS` moves it on and sets when
state presses land (`badge_held`: at once Live, on GO otherwise). Queued and
Blind outline the whole screen in their colour (`cn-edge`, `lv-edge`). No
segmented view or Go mode chips anywhere; `apps/ignition/tests/integration/badge.rs`
checks one badge on every tab. Next-Beat has no control yet: it waits for the
Lighting settings sheet (not built).

**Intent.** Never frozen while preparing the next look: the busker designs the
next section blind while hitting the current one live.

## AUTO

**Spec.** A planner that busks like a person: it reads the tempo, the song's
sections at the playhead and the looks and palettes, and queues the next look;
GO takes it, Reroll picks another. AUTO's **Plan** mode follows the song's
plan and cues instead, where the session has them ([layers.md](layers.md)).

**Intent.** The phone can run a show nobody programmed, and a programmed show
stays overridable press by press.
