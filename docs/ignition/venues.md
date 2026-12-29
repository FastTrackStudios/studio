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
safety clamp applies it after everything else, on every frame. A venue that
says no ceiling has none. A look's Strobe step on a venue with a ceiling of
8 Hz plays at 8 Hz at most, and so does a Fill or any effect: what's counted is
each fixture's light, the dimmer and the colour together, going down and up
again by a tenth of full or more, so a colour that flickers to black counts
too. "No strobes" (`light_safety.set_strobe` with `enabled: false`) opens the
shutters that strobe and lets no light flash more than once a second; a
ceiling below 1 is the same once a second. What a person does to all of the
light at once after it (Black out, Stop groove's held light, the grand master,
the on-stop rule's dark) isn't counted. A fixture's own
shutter strobe is slowed to the ceiling where its profile gives the speed in
hertz (a strobe range's `physical` span, or "1-20 Hz" in its meaning). Where it
doesn't, the shutter is held open and the dimmer strobes the
light at the ceiling; a fixture with nothing to dim is held open. A fixture's
flashes by either count together, and the strip says "Strobe slowed to 3 Hz".
(Wired.)

A rule in `safety.json` that names a group, role or tag the rig hasn't got holds
nobody, and is shown as the pairing's error.

`movement` says where moving heads may point, whatever a show asks for. A
venue with an audience in front of its movers has something like:

```json
{
  "movement": [
    {
      "target": { "Group": "Movers" },
      "max_deg_per_second": 180,
      "keep_out": [
        { "name": "Audience", "from": { "x": -6, "y": -12.5, "z": 0 }, "to": { "x": 6, "y": -3, "z": 2.2 }, "margin_deg": 8 }
      ]
    }
  ]
}
```

- **`keep_out`** is a box in the room, in the venue's own metres (as its
  focus points are). A head asked to point into it stops at its edge, lit. On
  its way past it, the head is dark. A head with no place in the venue stays
  dark, since nobody can tell where it points.
- **`margin_deg`** keeps the edge of the beam out as well as its middle: at
  least half the fixture's beam angle.
- **`max_deg_per_second`** is needed with a zone. Set it at or below what the
  heads can do, so that where they're told to be is where they are. When the
  engine starts, nobody knows where the heads point: one with a zone is dark
  for as long as its furthest turn takes at this speed.
- **`pan` and `tilt`** (`{"from_deg": -90, "to_deg": 90}`) limit how far they
  turn, from the head's centre.

Unpaired, a session holds the same rules itself (`light_safety.set_movement`).
What's being held shows in `lights_read.safety`: panic, strobes off, and how
many flashes, levels and heads were held in the last frame and since the
engine started. Nothing is limited until someone says so. A fixture under test
(`playback.test_fixture`) and a frozen stage are above all of this, as they
are above the strobe ceiling. Let go, and back from blind, a head with a zone
is dark until it has had the time to turn back at its speed. (Wired.)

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
