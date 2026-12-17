# Signal plans: a show's rig and patch changes as data

A plan is a JSON list of `signal_live` actions (`{name, args}`), applied in
order to the running Signal with one command:

```sh
python3 scripts/signal-apply-plan.py apps/signal/plans/recital-2026-12-12.json --signal /Applications/Signal.app/Contents/MacOS/signal
```

Back up Signal's home first (`profiles/`, `cues.json`): a plan replaces each
song's cues whole. `--dry-run` lists the steps. After applying, it prints
every song's change points as Signal resolves them (`get_changes`).
`apps/signal/tests/integration/recital_plan.rs` runs a plan against copies of Signal's
home and the library (`RECITAL_PLAN`, `RECITAL_SIGNAL_HOME`,
`RECITAL_LIBRARY`).

## The rules a plan relies on

- **No change means hold.** A song's cues are its change points only: a
  section with no cue keeps the patch playing. The first cue sets the
  song's starting patch. Nothing is derived from section names.
- Sections are the song document's: a repeated name's second is
  `"Tag (2)"`. Places come from the song's own sections and tempo map
  (the followed show's song seconds), so a skipped count-in still fires
  each section on its own bar.
- `alternate {every, with}` makes patches take turns inside a section
  every N bars (She's American's verses).
- A patch played by hand holds until the next change point; `auto_patches
  {on}` turns programmed changes off (manual) and back on (from the next
  change point).
- Synced delays play at the song's tempo: the followed show's, else the
  song document's map (`get_tempo`).

## Building a profile from the library

`profile_put_patch {profile, stack, patch, from, modules, simple, bypass}`
copies a base patch and *links* module presets (`"Amp/<preset>"`,
`"Drive/…"`, `"Time/…"`, `"Modulation/…"`): linked presets are laid on the
patch each time the profile loads, so improving a preset improves every
patch that uses it. A module owns its blocks (Amp: amp, cab, amp-r; Drive:
drive-1/2; Time: delay, delay2, verb, verb2; Modulation: chorus); a block
it owns that its preset doesn't set is bypassed. `simple`: gate →
captures → reverb → delay → chorus, compressors and limiters bypassed.

`song_override` reads, sets and reverts a song's overrides of its profile
(`{"song": "Amazing Grace", "change": {"change": "set", "scene": "Ambient",
"block": "dly1", "param": "mix", "value": 0.3}}`; no `scene`: song-wide;
`revert` with `block`/`param` or neither; `list`; `profile` names the song's
base profile), kept in `cues.json` under `overrides`, as the FX row keeps them.

`module_preset_save` / `module_preset_set` make and edit library presets;
`profile_check` flags all-wet delays, reverbs and choruses, feedback near
runaway, a compressor or limiter on, a non-slap delay in ms, two amps at
once; `profile_set_level` trims a patch's output.

## The recital plan (2026-12-12)

`apps/signal/plans/recital-2026-12-12.json`: the Gig profile (copied from
the Worship, Metal and Rock patches, not yet composed from module presets),
its switches, then every recital song's change points from the owner's
notes, and the set's other songs emptied (they hold). Not applied for the
show: the owner played an FM9.

Still to do before it's used: compose each Gig sound from module presets
(Amp, Drive, Time, a Modulation/Chorus preset to create) with `simple`,
run `profile_check`, match levels by rendering each patch, and add them to
the plan.
