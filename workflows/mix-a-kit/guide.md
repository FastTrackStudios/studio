Work from the numbers and say so: a measurement tells that two microphones add up, not that the kit sounds good. One step at a time, one drum at a time. Measure a stretch, never the whole song for a small change. Read a fader before you set it: `mixer.set_volume` takes a gain (1 is unchanged), not a difference.

A fader, a pan, a send or a block is put back with a mix snapshot. Items and edits are not in a snapshot: go back to a mark of the song's history for those.

## find

`read.get_tracks` lists the tracks with their folders. A kit is a folder with a folder or a track for each drum; under them microphones, samples and sometimes a fundamental track. Write down for each drum which tracks are the same hit heard twice: those are the `pieces` the run was told. A drum with one microphone has nothing to align.

Look at what is in the chains already (`effects_read.list_chains`). Processing that is there was somebody's choice: leave it, and say what you found.

If the stretch measures as silence, the audio isn't on this computer. Stop and say so.

## align

`listen.align_mics` for each drum: the track they add up in, its microphones, and times at which that drum plays by itself. The hits are where they play now, not where they were recorded. It says for each microphone where it is against the reference (`now`), and the change worth making (`chosen`); none is an answer too.

Make the change with an `align` block, first in that track's chain (`effects.add_block`, then `effects.set_block_parameter`): `delay_samples`, `invert` and the all-pass values exactly as they were answered, signs too (minus is earlier). A block's `id` is a number no other block in the song has. Never move the items of a kit for this: one microphone cut or moved alone comes apart from the rest at every edit.

If the best delay is at the edge of `max_ms`, widen it once. A room microphone is late because the room is there: leave it.

## even

`edit.set_up_kit` with group 1 and the kit's folder makes the microphones one group, `edit.detect` finds the hits, `edit_read.events` lists them. `edit.level` brings each stroke towards its own drum's middle. Start at a small `range_db`; ghost notes and accents are the playing, not a fault. Where samples play on the hits, `edit.set_strength` does the same for them: `{change: {even: {percent: 50}}}` over a fill, or one hit `{ids, change: {by: {velocity: 10}}}`.

Leave the step out where there is nothing to even: a programmed kit, or one already edited.

## stage

`gain_staging.match_loudness` on the kit's own track with its fader (`control: "fader"`), first with `dry_run` to read the move, then without. After this the kit stays. What should be louder than it moves; the kit doesn't.

## gate

One gate for each close microphone, keyed by its own drum. Set the threshold from the quietest stroke that must open it, not from the loudest. A drum that is hit rarely (a tom) must not lose its only strokes: check each of them with `listen.listen_hits`. A gate that isn't needed isn't made; the overheads and the room have none.

`listen.compare` with `exact` renders before and after from fresh copies: a gate remembers what it heard, so a warm copy can mislead.

## tone

Per drum first, then the bus. After each block set its output so the level is the same with it and without it: louder sounds better, and it isn't. `effects_read.get_block_analysis` says what a block does; `listen.compare` tries a change on a copy.

Two or three blocks a track are a mix. If you are on the sixth, go back to `align`.

## leave

Compression has moved the level: bring the folder's fader back to the target. Take a snapshot named for what it is, save the song, and report what moved in dB for each step, what you left alone and what a person should listen to.
