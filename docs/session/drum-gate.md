# Drum isolation in the Rescue chain

Use **Gate → Drum** on the six close mics. The settings below are plain
values. Set Reduction to −20 dB, Output to 0 dB and Ghost off throughout.
Use the pre-FX send for each external key. Kick In's 61-sample alignment
delay goes before its gate, after the send to Kick Out.

| Mic in the RPP | Mode | Key | Threshold (dB) | Length (ms) | Debleed |
|---|---|---|---:|---:|---:|
| Kick In | Kick | Input | −28 | 250 | 25 |
| Kick Out | Kick | Kick In | −28 | 250 | 25 |
| Snare Top | Snare Top | Input | −32 | 300 | 25 |
| Snare Bottom | Snare Bottom | Snare Top | −47.97 | 300 | 25 |
| T1 (floor tom) | Toms | Input | −55.80 | 600 | 0 |
| T2 (rack 2) | Toms | Input | −48.87 | 600 | 25 |

The current project labels the two gated toms T1 and T2. These are
the two Silencer instances on toms in the mix. Importing an RPP still
preserves the original plug-in. These settings are for substituting
Studio's own gate manually.

![Drum gate with the kick settings and a 20 dB cut](drum-gate/drum.png)

Drag a value vertically, click a switch to cycle, double-click to reset
or Alt+double-click to type. Enter applies the value and Escape cancels.
The meter compares the 150 ms RMS levels before and after the block,
corrected for output trim. CUT means at least 0.5 dB of net reduction.
This combines the main gate and HF expander. The taps span slightly
different audio at a transient because of look-ahead. The display reads
IDLE for silence or when the host lacks individual block taps, including
chains with multiple layers or modules.

## Measurements

Silencer 1.1.4, VST3 on Apple silicon, against Studio's DrumGate at
48 kHz. Both processed the same item edits, including mutes and fades,
before track gain, polarity, panning or later effects. Each mono source
was duplicated to the two main inputs of the reference, with the separate
key on the second stereo bus. The comparison uses one channel. A noise
probe measured 72 samples of audio delay on Snare Top and 240 elsewhere.
The minimal host's latency query returned zero, so the comparison removes
the measured delays. No fit for gain or time was applied.

The table covers 0–960 s of the edited project. A is Silencer and B is
Studio. All signal measurements are in dB. Bleed s counts the active
between-hit windows, in seconds.

| Mic | Hits | Bleed s | Suppression A / B | Attack level A / B | Attack error | Residual |
|---|---:|---:|---:|---:|---:|---:|
| Kick In | 390 | 850.03 | 9.619 / 9.619 | -0.084 / -0.084 | -83.7 | -72.5 |
| Kick Out | 388 | 832.98 | 12.282 / 12.282 | -0.059 / -0.059 | -85.4 | -69.7 |
| Snare Top | 243 | 857.2 | 14.559 / 14.560 | -0.050 / -0.050 | -77.9 | -78.2 |
| Snare Bottom | 243 | 807.6 | 5.721 / 5.725 | -0.036 / -0.036 | -103.9 | -52.8 |
| Floor T1 | 42 | 66.51 | 0.101 / 0.101 | 0.000 / 0.000 | -124.7 | -100.0 |
| Rack T2 | 41 | 66.62 | 3.028 / 3.028 | -0.059 / -0.059 | -100.0 | -85.3 |

Positive suppression means less energy between hits. Attack error and
whole-track residual are RMS of Studio minus Silencer relative to Silencer
in the corresponding windows. More negative is better. The two attack
levels are changes from the dry signal, in dB.

Hit windows come from the dry key alone. A third-order Butterworth
band-pass isolates 40–140 Hz for kick, 130–450 Hz for snare and 60–1000 Hz
for toms. In 5 ms RMS frames, take peaks within 18 dB of the 99.9th
percentile for kicks and snares. For toms, use 10 dB below the 99.9th
percentile of unmuted audio. A narrow 60–220 Hz tom mask missed the
rack attack and counted 558 peaks in 74 seconds, including bleed.
Require 8 dB prominence and 60 ms separation for every mic. Walk back
up to 25 ms to the 12 dB rise and score the first 25 ms. For bleed,
exclude 20 ms before through 150 ms after each onset and discard dry
frames below −85 dBFS. These are estimates. Sustains and quiet hits can
enter the bleed windows, and bleed can trigger the hit detector. Muted
tom edits contribute no suppression credit.

## Why the tom split changed

On the 325–346 s passage, the original rack tom left a −9.7 dB residual.
Below threshold, a 97 Hz pilot showed about 0.62 radians of lag after
delay compensation, twice the lag of Studio's 1 kHz split. A sweep put
the low-band corner at 500 Hz on both toms. Moving only their subtractive
crossover there brought the passage to −85.3 dB on rack and −100.9 dB on
floor. Across the full render, the original rack and floor residuals
were −9.2 and −27.1 dB. The 130 Hz–1 kHz detector band stays put.

A separate test held the main input at 0.05 and sent a 25 ms, 240 Hz
burst at 0.7 peak to the key. Kick Out reached 99% gain 2.94 ms before
the aligned burst and stayed above it for 74.44 ms past the end. Snare
Bottom measured 3.10 and 99.88 ms. Both reached about 0.128 gain halfway
through release, consistent with a 0.1 floor plus 0.9 times the fifth
power of the remaining fraction. The plateau includes detector decay,
50 ms hold and look-ahead.

A six-second probe combined a strong hit, quiet hit, 25 ms flam,
9 kHz cymbal-like burst, 142 Hz resonance and sustained 220 Hz bleed over
97 Hz and 8.2 kHz pilots. On Kick In the loud attack passed within
0.01 dB, the quiet attack fell 20.3 dB and the cymbal tail fell 47.6 dB.
Snare Bottom's lower threshold let the quiet attack through within 1.2 dB.
Across the six settings the synthetic residual was −72.6 dB or lower.
The results support the existing filtered peak detector, shaped release
and HF expander. They give no reason to add a learned noise profile or an
FFT stage for this mix.

## Reproduce

Use a scratch folder containing a copy named `input.RPP` and its copied
`Audio Files` directory. Keep all media and state files private. The
[scripts](../../features/dsp/dynamics/dynamics-dsp/tools/drum_gate)
are specific to this revision's track order, sources, routing and settings.
They require NumPy. Scoring also uses SciPy and SoundFile.

1. Build `cargo build --release -p dynamics-dsp --example drum_gate` in the
   Studio checkout. The example accepts f32 little-endian audio on stdin,
   with interleaved mono main and key samples when keyed.
2. From scratch, run `python3 "$TOOLS/prepare.py"`, with TOOLS pointing to
   that scripts directory. This makes the raw inputs, keys, probe and
   component states. REAPER's controller chunks were empty.
3. On the Mac with the installed reference, run
   `taskpolicy -b python3 "$TOOLS/reference.py"` in the scratch copy.
   The host runs one instance at a time and writes unaligned reference
   audio. It opens no audio device.
4. With the inputs and results together, run
   `python3 "$TOOLS/score.py" "$STUDIO/target/release/examples/drum_gate"`.
   STUDIO is the checkout path. This writes aligned 32-bit float WAV pairs
   in `AB/`. A is Silencer, B is Studio. Start at 5:30 for tom activity.
   Listen around 2:33.7 and 6:14.4 for the largest Snare Bottom differences.
5. Run `cargo test -p dynamics-dsp --lib gate` and
   `cargo test -p gate-engine --lib` for the DSP, latency and allocation
   checks. See [the CPU benchmark](../../PERF.md#drum-gate-2026-12-19-battleship).
   `GATE_SCREENSHOTS="$OUT" cargo test -p signal-view --lib gate_face`
   draws the control states in an existing output folder with fixture levels.
