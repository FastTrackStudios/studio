# Compressor audio checks

Studio and FabFilter Pro-C 3 processed identical 48 kHz stereo samples in
512-frame blocks. The reference was the macOS VST3 hosted by Pedalboard
0.9.26. Each render started from reset. Each 12-second input was trimmed
to −3 dBFS sample peak with one gain for both channels. Mono sources fed
both channels. Stereo link was 100%, knee 6 dB and mix 100%. Auto gain,
auto release, lookahead, oversampling, character and sidechain EQ were off.

The first table revisits the original comparison passages with the
current build. The second table uses separate excerpts held out of the
first tuning pass. They informed the subsequent Classic adjustment. Results apply to these passages and
settings. Other levels, tempos and material can produce different errors.

| Source | Threshold (dB) | Ratio | Attack (ms) | Release (ms) | Range (dB) |
|---|---:|---:|---:|---:|---:|
| Lead | −18 | 3 | 6 | 120 | 8 |
| Bass | −16 | 3 | 12 | 130 | 6 |
| Kick | −23 | 4 | 10 | 90 | 6 |
| Snare | −22 | 4 | 10 | 85 | 6 |
| Stereo drums | −16 | 2 | 20 | 120 | 4 |

Overall reduction is 20 log10(input RMS / output RMS) in dB. Negative
values mean boost. P95 is the 95th percentile of the absolute difference
in reduction between processors across non-overlapping 20 ms windows
with input RMS above −50 dBFS. This catches differences in timing that
can disappear from the overall number.

| Source | Style | Studio (dB) | Pro-C 3 (dB) | P95 difference (dB) |
|---|---|---:|---:|---:|
| Lead | Vocal | 5.90 | 5.79 | 1.00 |
| Lead | Clean | 2.96 | 2.43 | 1.12 |
| Lead | Classic | 2.40 | 2.22 | 0.71 |
| Lead | Versatile | 2.98 | 2.71 | 0.65 |
| Lead | Upward | −0.11 | −0.06 | 1.10 |
| Lead | TTM | 1.26 | 0.88 | 0.57 |
| Bass | Opto | 4.05 | 3.97 | 0.81 |
| Bass | Clean | 4.25 | 3.88 | 0.62 |
| Bass | Classic | 3.03 | 3.01 | 1.22 |
| Kick | Punch | 2.52 | 3.09 | 0.35 |
| Kick | Pumping | 3.85 | 4.13 | 0.52 |
| Snare | Punch | 1.96 | 1.97 | 0.16 |
| Stereo drums | Bus | 3.30 | 3.41 | 1.16 |
| Stereo drums | Mastering | 2.93 | 3.04 | 0.53 |
| Stereo drums | Clean | 2.09 | 2.34 | 1.07 |

## Fresh passages after detector and crossover changes

The baseline is commit `b0a472a9d`. Both builds processed exactly the
same audio as the reference. Control columns give threshold in dB, ratio,
attack and release in ms, and range in dB. The middle columns compare P95
error before and after. The final two columns give overall reduction.

| Source | Style | Controls | Before (dB) | Now (dB) | Studio (dB) | Pro-C 3 (dB) |
|---|---|---|---:|---:|---:|---:|
| Lead | Classic | −17 / 3 / 10 / 105 / 8 | 0.60 | 0.52 | 1.57 | 1.36 |
| Lead | TTM | −17 / 3 / 10 / 105 / 8 | 2.80 | 0.71 | 0.77 | 0.35 |
| Bass | Classic | −17 / 3 / 16 / 145 / 7 | 1.62 | 0.90 | 3.53 | 3.39 |
| Bass | TTM | −17 / 3 / 16 / 145 / 7 | 2.22 | 0.44 | 1.97 | 2.21 |
| Bass | Pumping | −17 / 3 / 16 / 145 / 7 | 1.49 | 0.20 | 5.69 | 5.70 |
| Kick | Pumping | −24 / 4 / 12 / 100 / 7 | 3.52 | 0.25 | 4.62 | 5.12 |
| Stereo drums | TTM | −15 / 2 / 15 / 120 / 5 | 6.72 | 0.94 | 0.66 | 0.65 |
| Stereo drums | Pumping | −15 / 2 / 15 / 120 / 5 | 2.34 | 0.82 | 4.00 | 4.04 |

Pumping now follows the peak before applying the range limit. Its
release accelerates as the peak recedes. The kick's peak still lost
3.67 dB in Studio and 4.41 dB in the reference. Classic initially increased lead P95 from 0.60 to 0.71 dB.
A longer attack and a 6 ms RMS window brought that back to 0.52 dB
while keeping bass P95 at 0.90 dB.

TTM uses separate gain cells below 88.2 Hz, between 88.2 Hz and 2.5 kHz,
and above 2.5 kHz. These crossover estimates came from tone phase sweeps
at unity ratio. The display shows the middle band's static curve. The
internal parallel blend uses the phase-matched crossover sum. The last
1% near fully dry fades to unfiltered bypass. An external parallel bus
with unfiltered audio can still show phase cancellation.

## Mixing implications

- Match gain reduction by ear and meter, especially on Pumping and TTM.
  On kick, Punch reduced the sample peak by 2.41 dB in Studio and
  3.26 dB in Pro-C 3. A low window error can still hide a transient.
- Studio keeps the Vocal ratio adjustable. The reference Vocal response
  stayed the same during a sustained tone sweep at ratios 1, 2 and 4.
  Studio's 1:1 remains unity with drive and makeup off.
- A silent external key left the bass sample-identical in all 12 Studio
  ducking styles. Internal feedback previously ducked it by 6.09 dB RMS
  in Classic at −32 dB threshold. The reference comparisons above use
  internal detection. Smash had no matching style on the tested VST3.
- Upward and TTM stop accumulating boost during silence. The gap test
  covered 20 ms to 3 seconds at 60 dB range. Quiet audio can still be
  boosted. Leave headroom and use a modest range.
- These are measurements of rendered audio. They do not assess subjective
  sound quality, the full mix, preset interchange or automatic gain matching.

## Repeating the checks

Build the offline example from the workspace root.

```sh
direnv exec . env CARGO_BUILD_JOBS=4 systemd-run --user --scope -p CPUWeight=5 -p IOWeight=10 -p CPUQuota=400% -- nice -n 19 cargo build -p dynamics-dsp --example compare_compressor
```

Pipe interleaved little-endian stereo float32 samples into
`target/debug/examples/compare_compressor Vocal -18 3 6 6 120 8 48000`.
The arguments are style, threshold, ratio, knee, attack, release, range
and sample rate. Read stereo float32 from stdout. For ducking, put
`--keyed` before the style and interleave main L/R and key L/R on input.
The example needs no external plug-in. The automated Punch and Pumping burst tests and TTM tone sweep use
measured reference levels and run without any session audio.

## Session insert comparisons

The last saved mixer snapshot contains 16 Pro-C 3 inserts. The open mix
contains the same 16 plus a VST2 instance and three Upward instances.
Fourteen of the 16 have identical parameter arrays. Two on the snare
sum differ. In particular the Clean attack changes from 0.1 to 15.01 ms.
The two audition copies retain the existing 49 Studio EQs, insert IDs,
order, bypass states, sends and automation. Only compressor slots differ.
The snapshot copy applies the snapshot's compressor settings to the
current project, including the four additional inserts. It does not
restore the rest of the mixer snapshot.

The native macOS VST3 loaded each saved 100-parameter FFBS state,
including the VST2 parameter bank in the VST3 component wrapper. The
VST3 supplied physical values for the nonlinear controls. A release
WebAssembly build of Studio's Rust compressor processed the same
inputs on the same Mac. The native Linux engine example independently
checked the conversion from named parameters.

Each row uses a separate eight-second validation passage, selected for
signal energy outside the calibration passage. Offsets are seconds
from the multitrack recording start. The lead uses the corresponding
project position, 30.5 seconds later in its source file. Inputs are dry
tracks or sums of their constituent microphones or instrument channels
with channel gain, polarity and pan. Each input pair peaks at −3 dBFS.
These are isolated insert comparisons. They exclude upstream plug-ins,
session automation and full-mix interaction.

Both renderers start from reset at 48 kHz in 512-frame blocks. For GR,
both use wet-only output without character, pan trims, makeup or auto
gain. Negative reduction denotes boost. Mean and P95 are absolute GR
errors in active 20 ms windows above −50 dBFS. Output Δ is Studio RMS
minus reference RMS on a second pass with the actual translated mix,
colour and trims. All measurements are in dB. Rounded values can hide
small differences.

### Sixteen snapshot inserts

| Slot | Source | Style | Offset (s) | Studio GR | Pro-C GR | Mean error | P95 error | Output Δ |
|---:|---|---|---:|---:|---:|---:|---:|---:|
| 2 | Drums | Bus | 300 | 1.46 | 1.56 | 0.24 | 0.51 | 0.10 |
| 3 | Drums | Punch | 300 | 10.72 | 11.59 | 0.82 | 1.63 | 0.39 |
| 7 | Kick sum | Punch | 300 | 4.73 | 5.21 | 0.41 | 1.09 | 0.48 |
| 13 | Kick in | Punch | 300 | 5.18 | 5.51 | 0.38 | 0.99 | 0.34 |
| 17 | Kick out | Opto | 300 | 9.73 | 9.63 | 0.55 | 1.78 | -0.10 |
| 25 | Snare sum | Bus | 300 | 2.34 | 2.44 | 0.48 | 0.86 | 0.10 |
| 28 | Snare sum | Clean | 300 | 15.04 | 14.31 | 0.62 | 1.67 | -0.73 |
| 32 | Snare top | Punch | 300 | 4.24 | 4.31 | 0.42 | 0.77 | 0.08 |
| 36 | Snare bottom | Clean | 300 | 8.97 | 8.85 | 0.24 | 0.69 | -0.12 |
| 52 | Floor tom | Clean | 300 | 2.58 | 2.51 | 0.05 | 0.12 | -0.06 |
| 61 | Rack tom | Clean | 300 | 1.78 | 1.57 | 0.22 | 0.41 | -0.20 |
| 85 | Bass | Classic | 300 | 12.20 | 13.10 | 0.96 | 1.48 | 0.90 |
| 88 | Bass | Opto | 300 | 6.12 | 7.82 | 1.74 | 2.08 | 1.70 |
| 100 | Acoustic | Opto | 540 | 6.00 | 6.85 | 0.78 | 1.47 | 0.85 |
| 112 | Lead | Clean | 220 | 5.90 | 5.48 | 0.31 | 0.69 | -0.42 |
| 113 | Lead | Opto | 220 | 4.56 | 4.37 | 0.54 | 0.96 | -0.20 |

Median P95 across the 16 inserts was 1.61 dB with a direct translation and 0.97 dB after timing and threshold calibration.

### Current snare settings and four additional inserts

| Slot | Source | Style | Offset (s) | Studio GR | Pro-C GR | Mean error | P95 error | Output Δ |
|---:|---|---|---:|---:|---:|---:|---:|---:|
| 25 | Snare sum | Bus | 300 | 2.34 | 2.44 | 0.48 | 0.86 | 0.10 |
| 28 | Snare sum | Clean | 300 | 5.65 | 5.75 | 0.42 | 0.85 | 0.10 |
| 70 | Cymbals | Versatile | 300 | 10.70 | 8.14 | 2.42 | 4.80 | 3.20 |
| 103 | Acoustic | Upward | 540 | -0.10 | -0.01 | 0.19 | 0.64 | 0.09 |
| 106 | Keys | Upward | 300 | -0.05 | -0.03 | 0.38 | 1.66 | 0.03 |
| 131 | Playback | Upward | 220 | -0.77 | -0.04 | 0.82 | 1.31 | 0.74 |

The cymbal preset is the least accurate translation. It combines
pre-compression Bright colour, independent wet and dry mid/side pans,
partial mid-to-side linking, side-only EQ on one detector band, auto
gain and parallel mixing. Studio approximates the colour and uses
linked stereo detection and stereo EQ. Check the cymbal level before
relying on this preset. The largest error among the original 16 is
the Opto on bass.

### Conversion choices

- Retain the saved internal detector selection in every case. The active
  snare sum has channels 3/4 connected. The snapshot also connects the
  kick out. Both routes were tested separately by switching to the
  external detector and feeding the pre-FX top snare or kick in. The
  key changed the output and a silent key nulled against the dry input
  with makeup off. The table uses the original internal selection.
- For this session's long releases, translate Bus attack and release
  by factors of 0.25 and 0.30, and Opto attack by 0.5. For Clean at
  fast attacks below 3 ms, scale release by 0.30. Otherwise scale both
  times by 0.45. Lower the Classic bass threshold by 3 dB. Scale
  Versatile release by 0.30 and Upward release by 3. Leave Punch as
  saved. These adjustments affect the audition copies only.
- Map independent dry and wet levels onto Studio's linear blend. For
  a dry contribution D and wet fraction W, use W/(D+W) for mix, apply
  the sum and common trim at input, and offset threshold equally.
  Wet gain goes to makeup. For fully wet inserts combine output trim
  and wet gain in makeup. Retain detector filters and oversampling.
- To replay a translated block, build the comp-engine example below
  and pass the block's plain parameters as name=value arguments.
  Input and output are interleaved f32le at 48 kHz. Add a key pair
  after each stereo frame only for external detection.

```sh
direnv exec . env CARGO_BUILD_JOBS=4 systemd-run --user --scope -p CPUWeight=5 -p IOWeight=10 -p CPUQuota=400% -- nice -n 19 cargo build -p comp-engine --example audition_comp
target/debug/examples/audition_comp style=0 threshold=-19.77 ratio=4 attack=1.5 release=300 schp=85 link=0.8
```

## Multiband external keys

Two saved Mix 4 inserts were loaded directly into the installed Pro-MB
VST3 on Voyager. A small VST3 host activated both stereo input buses and
the stereo output. A silent key left a steady tone unchanged. With a
live key the 60 Hz probe dropped from 0.200 to 0.106 and the 650 Hz
probe dropped from 0.200 to 0.170. Each instance started fresh.

Studio's release WebAssembly build and the native reference received
the same unnormalized 48 kHz stereo samples on Voyager. Bass combines
the three bass sources and uses the kick trigger source. The instrumental
test combines drums, bass, keys and playback with the lead vocal as key.
These isolated insert renders omit upstream plug-ins and fader automation.
They measure audible gain change within each band, including crossover
overlap. They do not read a proprietary gain meter.

Both inserts use dynamic phase, 100% mix and 1 ms lookahead. The audio
was aligned by the reported delays of 960 frames for Pro-MB and 48 for
Studio. The split points surround each active region. Bypassed bands
pass the remaining spectrum. The Bass key uses a 137.87 Hz low-pass with no high-pass.
The other keys follow their respective passbands.

| Band | Threshold | Saved ratio | Range | Knee | Saved attack / release | Studio attack / release |
|---|---:|---:|---:|---:|---:|---:|
| Bass 30–120 Hz | −50.16 dB | 8 | 6 dB | 6 dB | 0% / 15% | 0.8 / 30 ms |
| Instruments 400–1000 Hz | −69.53 dB | 4 | 2 dB | 12 dB | 10% / 30% | 4 / 140 ms |
| Instruments 1800–5000 Hz | −69.53 dB | 4 | 3 dB | 12 dB | 10% / 30% | 4 / 140 ms |

Each passage is eight seconds. Sum the stereo FFT power in each band
with an 80 ms Hann window and a 20 ms hop. Overall reduction is the
input/output power ratio in dB. Mean and P95 are absolute differences
in dB over windows within 40 dB of that band's peak input energy.

| Start (s) | Band | Pro-MB | Studio | Mean error | P95 error |
|---:|---|---:|---:|---:|---:|
| 280 | Bass 30–120 | 1.903 | 1.845 | 0.177 | 0.461 |
| 280 | Instruments 400–1000 | 1.272 | 1.277 | 0.073 | 0.188 |
| 280 | Instruments 1800–5000 | 1.864 | 1.934 | 0.136 | 0.326 |
| 80 | Bass 30–120 | 0.926 | 0.933 | 0.079 | 0.301 |
| 80 | Instruments 400–1000 | 1.149 | 1.208 | 0.061 | 0.078 |
| 80 | Instruments 1800–5000 | 1.946 | 1.951 | 0.123 | 0.219 |

### Bass key and recovery

The saved 30 Hz lower limit represents an open edge in this insert.
The reference attenuated a 15 Hz carrier by nearly the full 6 dB.
With a 20 Hz key at −41.94 dBFS peak, the 60 Hz carrier dropped by
4.25 dB in Pro-MB and only 0.04 dB with the original Studio settings.
Use one split at 120 Hz and bypass the upper band. Keep measuring
30–120 Hz so the comparison covers the same bins as before.

At 280 s the original translation gave 1.315 dB overall reduction and
1.752 dB P95 error. Removing only the key high-pass brought those to
1.833 and 1.354 dB. Removing only the 30 Hz audio split gave 1.432
and 1.692 dB. The key filter accounted for most of the missing depth.

Recovery also depended on key duration. At 100 ms after a 20 ms burst
the reference still attenuated by 0.56 dB, versus 2.73 dB for a 600 ms
burst. The old translation gave 3.36 and 3.41 dB. The lowest Clean
band now uses a fourth-order Butterworth low-pass and a slow follower
alongside the fast release for an external low-pass-only key with
manual release. The audition copy maps the saved 8:1 to 3:1 to match
the measured response. This ratio change applies only to this insert.

The original 80 s excerpt had 1.047 dB P95 error. Across twelve
eight-second Bass excerpts the highest revised P95 was 0.552 dB
at 360 s. Four additional excerpts held out of tuning at 40, 200,
680 and 760 s gave 0.301, 0.335, 0.389 and 0.396 dB respectively.
The two instrumental bands retained their previous results.
