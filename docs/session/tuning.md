# Tuning a vocal

The notes sung in an audio item's take, and what's asked of each. The recording is never changed: the notes are kept with the item, every edit is one undo step, and an item split, trimmed or copied keeps its notes. One voice at a time: a lead or one double, not a choir or a guitar.

The same operations by name (`session do`, MCP) and as `session tune`:

| | Action | `session tune` |
|---|---|---|
| Hear takes: their notes written down, nothing moved; the ones with nothing sung come back in `silent` | `tuner.analyse_takes {items, again?}` | `analyse 12` |
| Each note: name, cents off, how sure (0 to 1) | `tuning_read.list_tuned_notes {id}` | `notes 12` |
| What a tuning would do, and the doubtful notes | `tuning_read.propose_tuning {id, snap?}` | `propose 12 --key "A major"` |
| Snap to a scale by a strength; doubtful notes stay unless named or `doubtful` | `tuning.snap_tuned_notes {id, notes?, snap, doubtful?}` | `apply 12 --key "A major" --strength 0.8` |
| One note's pitch (57.5 is A3 and 50 cents); several moved by semitones | `tuning.set_tuned_pitch {id, note, pitch}`, `tuning.move_tuned_notes {id, notes, semitones}` | |
| How much drift or vibrato is kept: 1 as sung, 0 none | `tuning.set_tuned_drift`, `tuning.set_tuned_vibrato {id, notes?, amount}` | |
| Formant in semitones, gain in dB | `tuning.set_tuned_formant`, `tuning.set_tuned_gain` | |
| Transition to the next voiced note, 0–200 ms on each side of the join (default 40 ms). Press 7, then drag or type on the outgoing note. | `tuning.set_tuned_transition {id, notes?, milliseconds}` | |
| When a note starts and ends (at most 0.75 s from where it was sung) | `tuning.set_tuned_time {id, note, start, end}` | |
| Cut a note, join neighbours | `tuning.split_tuned_note {id, note, at}`, `tuning.join_tuned_notes {id, notes}` | |
| Take a note's edits back; play the take as recorded; forget its notes | `tuning.reset_tuned_notes`, `tuning.bypass_tuning`, `tuning.clear_tuning` | `bypass 12 on` |
| Render, hear again, and say how far each note landed from what was asked | `tuning_read.measure_tuning {id}` | `measure 12` |
| The take as tuned, to a new WAV file | `tuner.render_tuned_take {id, file}` | `render 12 Tuned.wav` |

## On screen

Select a vocal's audio item, open the editor panel and press **Notes**. The first time, **Find the notes** listens to the take (about a second for a minute of it; what it heard is kept beside the peaks, so not again). A comped voice is one line: every item on the track is shown.

- Each note is a blob at the pitch it plays, with the pitch curve through it; an outline is left where it was sung. Notes to check are marked, and Tab goes to the next.
- Drag a note up or down for pitch (Shift: free of the scale), its middle sideways for time, its edges for length. With the other tools (1 to 6: pitch, vibrato, drift, formant, gain, split) a drag up or down sets that amount.
- Double-click puts back what the tool in hand edits. Alt+double-click a value to type it.
- Snap (S) uses the scale and strength in the bar: on the notes picked, or on all but the doubtful ones. Time (Q) takes the same notes' starts to the arrangement's grid, as far as Timing says.
- The scale is the song's own key, or without one the key the notes fit best: look at it before a Snap, and pick another where it's wrong.
- P plays the notes picked, B compares with the recording.
- The keys are the `tuning` context of the keymap, so they can be changed.

## Times, defaults and doubt

Times are seconds of the recording: an item plays from its `offset`. A snap is `{scale: {root, kind}, strength, within, drift, vibrato}`, root 0 (C) to 11 (B). Its defaults are natural ones: four fifths of the way, notes within 8 cents left alone, drift cut to 0.7, vibrato whole.

`session tune` also works on a WAV file with no app running: `session tune propose Lead.wav --key "A major"`, `session tune render Lead.wav Tuned.wav --key "A major"`.

A note is **doubtful** when the listener wasn't sure of its pitch, it was sung nearest a note outside the scale, it's about as near one note as the next (over 38 cents off), or it's shorter than 0.08 s. Those are for a person, or for the melody written elsewhere, to decide.

A program can't hear whether it sounds right. Measure, list what moved, and have a person listen.

How it's heard and played, with the measurements: [`features/dsp/vocal-tuning/README.md`](../../features/dsp/vocal-tuning/README.md).

## Live: the pitch correction effect

`pitch-correction` tunes a voice as it's sung or played back, on a track in Session or in a Signal rig. It's an effect like any other: add it with `effects.add_block`, set it with `effects.set_block_parameter`, automate any of its parameters, save it as a preset (Signal has five to start from).

- **Where to go:** `key` and `scale`; `note-c` to `note-b` put one note on or off whatever the key says; `target` takes the notes from the key, from MIDI held on the track (any octave, the key while none is held), or from the song's chords (the key, bent by the chord: over A major in C, C♯ for C).
- **How:** `speed` (0 ms is the hard-tuned sound, with `vibrato` at 0), `humanise` (long notes slower), `vibrato` (how much of the singer's stays), `amount`, `formant`, `mix`.
- **`latency`:** Playback is exact, a few milliseconds late by `voice`, and the graph makes up for it. Live is half a millisecond late, the correction following a period behind.

In a Signal rig the notes can be the key's or MIDI's (what the rig's track plays). A rig's blocks aren't told the song, so there `Chords` is the key.
