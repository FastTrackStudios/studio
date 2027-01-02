<!-- Made from workflows/mix-a-kit/ by `UPDATE_WORKFLOWS=1 cargo test -p workflows`: edit it there. -->

# mix-a-kit

Mix a multitrack drum kit from its microphones: polarity and alignment, even hits, the level everything else is mixed against, gates, then tone.

Work from the numbers and say so: a measurement tells that two microphones add up, not that the kit sounds good. One step at a time, one drum at a time. Measure a stretch, never the whole song for a small change. Read a fader before you set it: `mixer.set_volume` takes a gain (1 is unchanged), not a difference.

A fader, a pan, a send or a block is put back with a mix snapshot. Items and edits are not in a snapshot: go back to a mark of the song's history for those.

Told:

- `kit` (needed): The kit's folder or bus, by track id.
- `pieces` (needed): Each drum with more than one microphone: {sum, mics, hits}: the track they add up in, the microphones' track ids, and a few seconds at which that drum is hit alone.
- `span` (needed): The stretch measured, {from, to} in seconds: a loud section, 4 s or more.
- `target_lufs` (`-23.0`): The kit's integrated loudness.

## 1. find

Know the kit's tracks and hear that it plays in the stretch.

With `read.get_tracks`, `read.get_items`, `effects_read.list_chains`, `listen.measure_mix`.

`read.get_tracks` lists the tracks with their folders. A kit is a folder with a folder or a track for each drum; under them microphones, samples and sometimes a fundamental track. Write down for each drum which tracks are the same hit heard twice: those are the `pieces` the run was told. A drum with one microphone has nothing to align.

Look at what is in the chains already (`effects_read.list_chains`). Processing that is there was somebody's choice: leave it, and say what you found.

If the stretch measures as silence, the audio isn't on this computer. Stop and say so.

Done when:

- the kit sounds in the stretch (`listen.measure_mix`, `rows/*/figures/loudness/integrated_lufs` must be at least -60.0)

## 2. align

Each drum's microphones add up: none is late, early or the wrong way up against the others.

With `listen.align_mics`, `effects.add_block`, `effects.set_block_parameter`, `listen.listen_hits`.

`listen.align_mics` for each drum: the track they add up in, its microphones, and times at which that drum plays by itself. The hits are where they play now, not where they were recorded. It says for each microphone where it is against the reference (`now`), and the change worth making (`chosen`); none is an answer too.

Make the change with an `align` block, first in that track's chain (`effects.add_block`, then `effects.set_block_parameter`): `delay_samples`, `invert` and the all-pass values exactly as they were answered, signs too (minus is earlier). A block's `id` is a number no other block in the song has. Never move the items of a kit for this: one microphone cut or moved alone comes apart from the rest at every edit.

If the best delay is at the edge of `max_ms`, widen it once. A room microphone is late because the room is there: leave it.

Done when:

- no microphone would add more moved or turned over (`listen.align_mics`, `mics/*/chosen` must be empty)

## 3. even

Strokes meant alike sound alike, before anything compresses them.

With `edit.set_up_kit`, `edit.detect`, `edit_read.events`, `edit.level`.

`edit.set_up_kit` with group 1 and the kit's folder makes the microphones one group, `edit.detect` finds the hits, `edit_read.events` lists them. `edit.level` brings each stroke towards its own drum's middle. Start at a small `range_db`; ghost notes and accents are the playing, not a fault. Where samples play on the hits, `edit.set_strength` does the same for them: `{change: {even: {percent: 50}}}` over a fill, or one hit `{ids, change: {by: {velocity: 10}}}`.

Leave the step out where there is nothing to even: a programmed kit, or one already edited.

Done when:

- the kit's hits are found (`edit_read.events`, `events` must not be empty)

## 4. stage

The kit at its level, set once. Everything else is mixed against it.

With `gain_staging.match_loudness`, `listen.measure_mix`, `mixer.set_volume`.

`gain_staging.match_loudness` on the kit's own track with its fader (`control: "fader"`), first with `dry_run` to read the move, then without. After this the kit stays. What should be louder than it moves; the kit doesn't.

Done when:

- the kit is at its level (`listen.measure_mix`, `rows/*/figures/loudness/integrated_lufs` must be within 0.5 of its `target_lufs`)

## 5. gate

Each close microphone open for its own drum only, with nothing of the drum lost.

With `effects.add_block`, `effects.set_block_parameter`, `effects.set_block_key`, `listen.compare`, `listen.listen_hits`.

One gate for each close microphone, keyed by its own drum. Set the threshold from the quietest stroke that must open it, not from the loudest. A drum that is hit rarely (a tom) must not lose its only strokes: check each of them with `listen.listen_hits`. A gate that isn't needed isn't made; the overheads and the room have none.

`listen.compare` with `exact` renders before and after from fresh copies: a gate remembers what it heard, so a warm copy can mislead.

Done when:

- the gates took nothing the level was set on (`listen.measure_mix`, `rows/*/figures/loudness/integrated_lufs` must be within 1 of its `target_lufs`)

## 6. tone

Compression and EQ for each drum and the bus, each matched in level so it is chosen by its sound.

With `effects.add_block`, `effects.set_block_parameter`, `effects_read.get_block_analysis`, `listen.compare`.

Per drum first, then the bus. After each block set its output so the level is the same with it and without it: louder sounds better, and it isn't. `effects_read.get_block_analysis` says what a block does; `listen.compare` tries a change on a copy.

Two or three blocks a track are a mix. If you are on the sixth, go back to `align`.

Done when:

- nothing clips (`listen.measure_mix`, `rows/*/figures/loudness/true_peak_dbtp` must be at most -1.0)

## 7. leave

The kit back at its level after the tone, a snapshot to come back to, saved.

With `listen.measure_mix`, `mixer.set_volume`, `mix_snapshot.take_snapshot`, `project_file.save_session`.

Compression has moved the level: bring the folder's fader back to the target. Take a snapshot named for what it is, save the song, and report what moved in dB for each step, what you left alone and what a person should listen to.

Done when:

- the kit is at its level (`listen.measure_mix`, `rows/*/figures/loudness/integrated_lufs` must be within 0.5 of its `target_lufs`)
- the song is saved (`project_file_read.list_versions`, `versions/unsaved` must be false)
