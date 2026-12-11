# Venue portability

Back to [the guide](README.md). Every show must run on any venue: the room138
mobile rig, a club rig, an outdoor rig. This page is how.

## Mapping a rig to roles

**Spec.** A venue binds each profile role to its own groups (`patch.set_bindings`,
the venue's files; `features/lighting/WIRING.md`, "A session and its venue").
The library's example role maps (`library/venues/*.json`, in the
[reference](REFERENCE.md#example-venues-data)) show the shape:

```json
{ "name": "club rig",
  "strobe_ceiling_hz": 8,
  "roles": { "key": ["Front Pars"], "wash": ["LED Wash"], "back": ["Back Truss"],
             "beams": ["Moving Heads"], "movers": ["Moving Heads"],
             "blinders": ["Blinders"], "strobe": ["Strobe"], "house": ["House"] },
  "missing": ["towers", "bars", "floor", "audience"],
  "sides": "from fixture positions", "points": ["Vocal", "Drums", "Centre"] }
```

**Intent.** Programming a venue is saying which of the things it already has
plays each role, once; every show then plays there.

**How to map a new rig:** list its groups (`studio do patch_import.rig`), bind
each to the role that matches its *job* (faces → key; anything behind the band
→ back; pixel bars → bars; beam movers → beams), set its focus points (stage
points) by name, and its strobe ceiling. A group can serve two roles (a club's
moving heads are both beams and movers).

## Sides, zones and order from positions

Sides (left/right/centre), zones (upstage/downstage, outer/inner, top/bottom,
odd/even) and orders (left-to-right, centre-out, bottom-to-top, around) are
worked out from each fixture's placed position, so a show never says "Tower 1"
or "x > 1.2 m". Effects that need places read normalised coordinates among
the fixtures they play on (`light_effect_library::places`): `f.side` −1..1
across (stage right −1), `f.height` and `f.depth` 0..1, `f.rank` in order
across, `f.column`/`f.columns` (fixtures within 30 cm across stand in one
column: a tower, a truss position) and `f.row`/`f.rows` (within 5 cm in
height: a row of a tower). "The top of the towers" is `f.height`, "tower 1"
is `f.column == 0`, "the outer towers" is `math.abs(f.side) > 0.6`; on a rig
of two trusses of eight they mean the same thing. An effect that still had to
read metres, group names or lamp counts would be marked **not portable** in
the [reference](REFERENCE.md), with why; none in the factory library does.

## Fallbacks

When a venue has nothing for a role, it plays as the first role in its
fallback chain the venue does have (`library/roles.json`,
`ignition_library::resolve`). The engine follows the chains the default
profile declares (a profile role's `fallback`): today `Towers` → `Back`,
`Blinders` → `Audience` → `Wash`, `Strobe` → `Wash` → `Back`. A show naming
one of them on a venue that leaves it unbound plays on the fallback's
fixtures and says so (an `unmapped` finding with `fallback: "role Wash (for
Strobe)"`, `show_import::pairing`); the other roles' chains are the
library's, followed by `resolve` and the reference, not yet by the engine:

| Role | Falls back to | Why |
|---|---|---|
| towers | back | most rigs have no towers; a fall reads on any back light ordered by height |
| beams | movers → back | beam parts on wash movers, else the back |
| movers | beams → back | |
| bars | floor → back | the accent layer moves down, then back |
| floor | bars → key | |
| blinders | audience → wash | a white flash on the room, else the wash in white |
| strobe | wash → back | a dimmer flash, within the strobe ceiling |
| audience | house → wash | |
| key | wash | |
| house | — | a finding: nothing can stand in for the house lights |

## Strobe ceiling and safety

A venue's `safety.json` sets `venue_ceiling_hz` and protected fixtures; the
safety clamp applies it after everything else, on every frame. A look's
Strobe step on a venue with a ceiling of 8 Hz plays at 8 Hz at most. (Wired.)

## Unmapped findings

A name nothing on the venue answers (a role with no binding and no fallback, a
group, a point) is a typed `unmapped` finding (the name, what it was taken
for, what uses it), never silent dark: `lighting.check` and
`patch_import.pairing` list them. Removed library items are the same kind of
finding ([README](README.md#versioning-and-updates)).

## Per-venue versions

A venue may want a different version of a look or an effect (a tighter
strobe, a wider sweep): a user-layer item of the same id on that venue's
machine, or the per-venue cue override ([layers.md](layers.md#the-per-venue-override-optional-never-the-default)).
