# The two layers: the system, and the song's own moments

Back to [the guide](README.md).

**Spec.** A show is two layers:

1. **The system (~95%)**: looks, colour presets and tagged effects from the
   library, played by a **per-song plan** (or by a person on the busk).
2. **Intent cues (the rest)**: the moments only this song has (chart hits,
   stops, one-off moves) written into the song as *intent*: when, what, how
   strong, which role, which colour slot. Never fixtures.

**Intent.** The recital analysis found today's busk gets every song "close
enough" (~70%); a plan takes it to ~92%; energy-relative hits, drum-following
effects, role-slot presets and venue-independent targets to ~95%. What's left
(about 300 cues over 18 songs) is genuinely song-specific, and as intent it
still plays on any venue and adapts when the library improves.

Both live **in the song's session** (its desk's `plan` and `cues`, their
JSON), never in the library: the library's `plans/` and `cues/` are examples
of the formats. Write them into a song with `studio plan <plan.json> --cues
<cues.json> --song "<title>"` (each file read as its format first; the song
named, open or not, and an open song elsewhere left as it is), or
`desk.set_ignition_plan` / `desk.set_ignition_cues`. AUTO's **Plan** mode plays
them (`launcher_model::plan_player`; what plays and what doesn't yet is the
guide's status table).

## The plan

The song's plan (written from a file like `plans/<song>.json`). One entry
per section, by the song's region name or by bars:

```json
{
  "song": "Template rock song",
  "about": "what the song is, in a line",
  "preset": "warm",
  "sections": [
    { "section": "Verse 1", "look": "groove-drive", "energy": 0.28, "focus": "lead", "preset": "cool" },
    { "section": "Pre-Chorus", "look": "groove-drive", "energy": { "from": 0.44, "to": 0.92 }, "focus": "all",
      "timed": [ { "at": "-1.1", "action": "build", "length_beats": 4, "fx": { "tags": ["riser"] } } ] },
    { "section": "Chorus 1", "look": "driving-chorus", "energy": 0.36,
      "timed": [ { "at": "1.1", "action": "hit", "strength": "hard" } ] }
  ]
}
```

| Field | Spec | Intent |
|---|---|---|
| `preset` | the song's colour preset id | one place to say the song's colours |
| `section` / `bars` | a region name (the song's second of a name is the plan's second, and the plan's last goes for the rest), or `[from, to]` bars | sections follow the session's regions; bars where there are none |
| `look` | a look id (or a hold; `house-talking`, the overlay, turns Talking on over the look before it) | function, not colour |
| `energy` | `0.4`, or `{from, to}` ramped across the section (`steps_every_bars` to step rather than glide) | sections grow; the ramp replaces hand-placed level changes |
| `focus` | dark, silhouette, ambient, lead, all (an older plan's `talking` still reads: the Talking toggle on for the section) | who is seen |
| `preset` (section) | a preset id, or a variant name of the song's preset | a section colour change |
| `fx` | per action (`hit`, `fill`, …): `{tags}` or `{name}` | pins what an action fires here instead of a random pick |
| `timed` | presses at a time: `at` (`bar.beat` in the section; `-1.1` = a bar before its end; `end`), `action` (hit, fill, build, stop, stop-groove, ending), `length_beats`, `strength`, `target`, `fx` | builds into the next section, stops, the downbeat hit |

**How it plays** (wired, AUTO's Plan mode): the player follows the
transport (the song's regions and bars) and fires *the same presses the
busker would*: as a section starts, its look (a library look seeded onto the
desk where it has none of its name) lands at its energy and focus, the
song's preset (or the section's, or a variant of the song's) is written into
the `Live` scheme; a ramp moves the energy fader as the section goes; each
timed action presses Hit, Build, Fill, Stop, Stop Groove or Ending, with its
pinned FX (by name or tags) or the look's band pick, held for its length.
So anything it does can be overridden by hand: a person's energy is theirs
until the next section (the ramp lets it be), a look or focus they press
stays theirs until the next section (the plan only sets them as one
starts), and **Follow plan** gives everything back. Played from earlier (a
seek, a loop) it plays again from there.

## Intent cues

The song's intent cues (written from a file like `cues/<song>.json`). One
cue per moment:

```json
{ "id": "stabs",
  "when": { "follow": { "piece": ["crash", "snare"], "threshold": 0.8, "min_gap_beats": 1,
                        "sections": ["Intro", "Hook", "Hits"] } },
  "what": "stab", "strength": "max",
  "target": { "roles": ["all"] }, "colour": { "slot": "hit" },
  "duration_beats": 0.5,
  "timing": { "dimmer": { "in_beats": 0, "out_beats": 0.5 }, "colour": { "snap": true } } }
```

| Field | Spec | Intent |
|---|---|---|
| `id` | unique in the file | a per-venue override and the busk name cues by it |
| `when` | `{"at": "33.1"}` (bar.beat on the tempo map, `33.1.5` = the and of 1), `{"at": ["49.1", "49.3"]}`, or `{"follow": {…}}`: a rule over the session's events: `piece` (drum pieces from hit items), `marker` (cue markers), `beat`/`bars` (every n), with `threshold`, `min_gap_beats`, `sections` | 55 hand-placed stabs become one rule that follows what the drummer plays |
| `what` | `hit`, `stab`, `stop`, `blackout`, `cut-except`, `move`, `build`, `swell`, `pattern` | the musical event, not the light |
| `strength` | relative `ghost`, `soft`, `accent`, `hard`, `max` (scaled by the look and energy), a number 0–1, or `{"absolute": 1}` | intent hits grow with the show; `absolute` is the escape hatch |
| `target` | `roles` (or `all`), `side`, `zone`, `order`, `except`, `points` | who, by job and place |
| `pattern` | a sequence of targets over a run (`{"steps": …, "repeat": …}`, `{"to": "point:Vocal"}`) | falls, climbs, converges |
| `colour` | `{"slot": "hit"}` (a preset slot) or a colour family, never RGB | follows the song's preset and its variants |
| `duration_beats`, `decay_beats` | beats | musical time |
| `timing` | per attribute (`dimmer`, `colour`, `position`): `in_beats`, `out_beats`, `snap` | the per-attribute timing an import used to lose |
| `fx` | `{"tags": [...]}` or `{"name": "ootb charge"}`, params in beats and shares of a zone | reuse library effects |
| `note` | why | the next person |

**Resolution on a venue**: roles → the venue's groups (then fallbacks), sides
and order → fixture positions, points → focus points; anything unresolved is a
typed `unmapped` finding, never a silent dark.

### The per-venue override (optional, never the default)

A venue may own `overrides/<song id>.json`: keyed by cue id (or by `what` +
`target`), it pins fixtures or swaps an effect for that venue only. Use it
when a venue has something special (a hand-focused special, a real strobe
where the show wants one). The show itself never names a fixture.

## Runtime layering (bottom to top)

| # | Layer | Rule |
|---|---|---|
| 1 | look × energy × focus × preset (from the plan or the busker) | the base state |
| 2 | the look's continuous effects (incl. drum-following) | ride on the base |
| 3 | realtime actions (Hit, Fill, Build, Stop, Ending) | the busker's presses |
| 4 | song intent cues | dimmer HTP or relative; colour LTP for the cue's duration |
| 5 | holds and Stop / Stop Groove | suppress 3–4 while active |
| 6 | masters | scale 2–4 (INT, size, speed) |
| 7 | safety clamp | the venue's strobe ceiling, protected fixtures and where its moving heads may point; the ceiling is held again on the bytes sent, after the stop rule, black out, panic, blind and the grand master |

The busker can set song cues to All / Hits only / Off and mute categories;
cue blocks are pressable as buttons (Sad But True's ending played twice);
Blind previews cues and the plan.
