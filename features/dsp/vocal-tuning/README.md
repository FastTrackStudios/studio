# Vocal tuning

A take's notes, edited by hand or snapped to a scale, without touching the recording.

| Crate | Is |
|---|---|
| `vocal-tuning` | the notes, what's asked of each, every action and its rule, scales and proposals. The notes live in the audio item's own data, a field a note (`tune:<id>`), in seconds of the recording |
| `vocal-tuning-dsp` | hearing a take (pitch, a mark on every period, notes) and playing its edits |
| `vocal-tuning-engine` | hears each recording once, off the audio thread, and hands the item player its tuned takes; analyses, measures and writes them |
| `pitch-correction` | the live effect's controls, and which notes it goes to: the key's, a note's own switch, MIDI's, the song's chords |
| `pitch-correction-dsp` | its sound: a voice's period found as it's sung, the note meant, the voice played a period at a time on it |
| `pitch-correction-engine` | it as a processor, with what it hears for its page |

Using it, by hand or as an agent: [`docs/session/tuning.md`](../../../docs/session/tuning.md).

## How it's heard

SwiftF0 (Lars Nieradzik, code and weights MIT, 92 KB, run in plain Rust: `pitch-detection-dsp::swift_f0`) says where the voice is and roughly how high. Its author notes that part of its training data doesn't allow commercial use, and that MIT covers only his own work. From there each period is found in the waveform itself, which gives the pitch to a cent or two. Notes are cut by the cheapest-cut method of the same project.

Against pitch that's known (`cargo run --release -p vocal-tuning-dsp --example listening -- <folder>`), 40 solo singers marked by hand (vocadito, CC BY 4.0, 2026-12-24):

| | voiced heard | octave errors | other errors | median off | 95th percentile |
|---|---|---|---|---|---|
| YIN, as `analyze` runs it | 92.1 % | 1.17 % | 2.33 % | 5.4 cents | 28.7 cents |
| SwiftF0's frames | 98.5 % | 0.14 % | 1.73 % | 4.5 cents | 25.3 cents |
| SwiftF0 and the waveform's periods | 98.2 % | 0.11 % | 0.84 % | 1.6 cents | 16.3 cents |

Notes found where a person marked them (within 50 ms, F1): 0.84, and at that pitch (50 cents) 0.78; the older segmenter on YIN got 0.69 and 0.57. A false alarm (heard as voiced where the marks say it isn't) is 12.5 % of unvoiced moments, mostly the edges of notes. Hearing a four-minute take takes about four seconds.

## How it's played

Pitch-synchronous overlap-add: a period either side of each mark is one grain, laid out closer together or further apart. A grain keeps its shape, so formants stay; moving the formants is reading the grains faster or slower. What isn't edited is copied sample for sample. The whole layout (`Plan`) is worked out ahead; playing it only reads and adds.

Shifting whole takes by so many cents, median and 95th percentile of the error in the pitch heard, and how much the colour changes (mean difference of 32 bands, dB, bands 60 dB under the loudest left out; made-up voice: from the true voice at that pitch):

| +100 cents | made-up voice, off | colour | 8 real singers, off |
|---|---|---|---|
| this | 0.3, 3.2 cents | 1.9 dB | 1.1, 15 cents |
| phase vocoder (`stretch-dsp`) | 0.5, 4.4 | 3.3 | 1.7, 25 |
| WORLD | 0.6, 4.6 | 2.5 | 3.1, 24 |

| this, asked | 0 | +30 | +100 | +300 | −100 | −300 |
|---|---|---|---|---|---|---|
| made-up voice, median off (cents) | 0.0 | 0.3 | 0.3 | 0.2 | 0.3 | 0.2 |
| colour (dB) | 0.0 | 0.7 | 1.9 | 2.5 | 2.0 | 2.4 |

(At 0 every period is laid out again on purpose; a note nobody edited is the recording, bit for bit.)

## Live

`pitch-correction` can't look ahead further than its delay. It finds the period at 12 kHz every 2.5 ms, then exactly in the samples; picks the note, judging a voice that has settled by its middle over a vibrato's turn, so a wide vibrato doesn't flicker between two notes; and plays one period after another, each taken where the waveform agrees with the last. A grain keeps its shape, so the formants stay.

Measured 2026-12-24 (`cargo run -p pitch-correction-dsp --example measure`, the dev profile, on a busy machine: the share of a core is an upper bound), a made-up voice held 35 cents flat, speed 0, heard by the note editor's detector:

| voice | delay, Playback | delay, Live | off after, 95th percentile | of a core |
|---|---|---|---|---|
| low male, 98 Hz | 15.9 ms | 0.5 ms | 0.0 cents | 2.5 to 3.9 % |
| tenor, 220 Hz | 10.5 ms | 0.5 ms | 0.0 cents | 1.4 to 2.1 % |
| alto, 440 Hz | 10.5 ms | 0.5 ms | 0.1 cents | 1.2 to 1.4 % |
| soprano, 880 Hz | 6.4 ms | 0.5 ms | 0.3 cents | 1.3 to 1.4 % |

At a melody's note changes the sharpest corner in the waveform is within 0.5 dB of the voice's own there: no clicks.

Three 12-second passages of a real lead vocal, at 25 ms with the vibrato kept: held moments go from 22 to 34 cents off the key (median) to 8 to 9, with no octave jumps.
