# Programming a new show, step by step

For agents and people. Back to [the guide](README.md). Read
[concepts.md](concepts.md) first; keep [REFERENCE.md](REFERENCE.md) open.

**Aim:** ~95% of the song from the library (a preset + a plan of looks, energy
and focus), the rest as a handful of intent cues. If you find yourself writing
a lot of cues, a look or effect is missing from the library: add it (step 9).

### 1. Know the song

- Its sections, hits and markers, read, not detected:
  `studio do listen.analyze_song song="<title>" --socket $S` (`session.hits`
  per kit piece, `sections`, `markers`, `cues`; then energy per section).
- The chart (sections, hits, stops, kicks, builds) and what the artist asked
  for. Write down, per section: its energy (0–1), who should be seen, and any
  moment that is *this song's* (a stab pattern, a cut, a move).

### 2. Pick the colour preset

Find one in the reference's presets whose slots fit (Back, Accent, Front,
Hit). None fits: add `library/presets/<song>.json` (a song preset, with
`variants` for sections that change colour). Colours must be the profile's
colour names.

### 3. Pick a look per section

Match each section's *function* to a look (the reference's "When" and "Avoid"
lines): intros that grow → Cinematic Hang; quiet verses → Intimate Verse;
grooving verses → Groove Drive; choruses → Driving Chorus (last one → Payoff
Wash); bridges → Open Space; riffs → Riff Hammer; solos and "go crazy" →
Peak Chaos; outros → Ember Fade; held moments → Still Picture; between songs →
a hold, with Talking on (House / Talking: the toggle laid over whatever plays).

### 4. Set energy and focus

Per section an energy (or a ramp `{from, to}`) and a focus. Leave headroom:
the first chorus is not the last chorus's energy. Silhouette where the band
shouldn't be seen; Lead where one person carries it.

### 5. Timed actions

Builds into the next section (`build` a bar before the end, by tags or a
named effect), stops, the downbeat hit of a chorus, the ending. Only pin `fx`
where a random pick from the look's palette would be wrong.

### 6. Write it down as a plan

A plan file in the [plan format](layers.md#the-plan), starting from the
library's `plans/template-rock-song.json`; write it into the song's session
(step 8).

### 7. Intent cues for what's left

Only what the plan can't say: chart hits that aren't on every beat, stab
patterns (as one `follow` rule, not one cue a stab), cuts, one-off moves.
Each by role, strength (relative), colour slot. A cue file in the
[cue format](layers.md#intent-cues).

### 8. Check it

- `cargo test -p ignition-library` checks every look, preset, effect, tag,
  role and reference the plan and cues name.
- Roles only: no group names, fixture numbers, metres or lamp counts.
- On the venue(s): `studio do lighting.check --socket $S` lists `unmapped`
  findings; resolve each by binding a role or relying on a fallback
  ([venues.md](venues.md)).

### 9. Add the missing pieces to the library

Anything you needed that the library lacked (a look, a preset, an effect, a
hit type, a tag) goes into the library, named by function, with its intent,
tags and portability, and the reference regenerated, the version bumped and a
PR opened ([how](README.md#promoting-an-item)). Never leave it as a one-off.

## Putting it in the song and playing it

- **Into the song:** `studio plan <plan.json> --cues <cues.json> --song
  "<title>"` reads each file as its format (refusing one that doesn't read)
  and writes it into that song's session, open or not, leaving an open song
  elsewhere as it is. An empty file clears it.
- **Played:** on the phone, AUTO with **Plan** on (beside Auto, where the
  song has a plan): the plan's looks, energy, presets and timed presses, and
  the cues at their bars, as the transport plays. Press anything to take it
  over; **Follow plan** hands it back.
- **Busked:** record each look's cells on the desk (Ignition's Looks page, or
  `desk.record_look_cell`), set the Colour Presets, tag palettes; play it from
  the phone, with AUTO.
- **Programmed on the timeline:** `lighting.add_lane`, `lighting.place` and
  `lighting.change` per section and per cue (`docs/agents/lighting-live.md`),
  placing library effects by name (`effect_library.list_effect_files` gives
  each one's `tags` and `not_portable`), targeting roles, never groups.
