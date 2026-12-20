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
