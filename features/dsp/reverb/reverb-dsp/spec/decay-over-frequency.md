# Decay over frequency

A reverb's tail doesn't fall evenly: each frequency has its own decay time.
`ReverbChain::tail` (and `ReverbController::tail` on the engine) says what
those times are for the settings it has: 128 log-spaced frequencies from
20 Hz to 20 kHz, and one time for the whole. In seconds, infinite where the
tail holds.

## Where the numbers come from

- **An engine whose tail recirculates** is worked out from the coefficients
  its loop runs on: a loop that takes `P` seconds and loses `L(f)` dB rings
  `60 · P / L(f)` seconds. Shimmer and Chorale feed pitch-shifted copies
  back, so their frequencies feed each other; those are followed as power
  through time (`primitives/pitched_tail.rs`).
- **Cloud** goes through its own measured decay table, since its first pass
  alone rings for seconds.
- **The convolution and Reflections** have no loop. Their impulse response is
  rendered and measured.
- **Non-Linear** has a window, not a decay: its length is what is told, at
  every frequency.

## The decay bands

A band multiplies the decay time around its frequency. It is a filter inside
the loop with a gain of `L(f) · (1 − 1/r)` dB, designed from the loop's own
loss, so a boost comes towards unity and never past it: at least 5 % of the
loss is left at every frequency, whatever the bands add up to.

They work on every recirculating engine. They do nothing useful on the
convolution, Reflections, Velvet (a fixed envelope of taps) and Non-Linear (a
window): `Profile::decay_bands()` is false there. Those keep what they did
before, the bands' average as a low and a high multiplier.

## Against the measured decay

`cargo test -p reverb-dsp tail:: -- --nocapture`. Each setting's impulse
response (Swell: a second of noise) is timed in eight octave bands from
63 Hz to 8 kHz, −5 to −35 dB, doubled. The curve is read through the same
band-pass, which lets a longer-ringing neighbour through. Errors in %,
125 Hz to 8 kHz, mean and worst; size and the rest at their defaults,
modulation 0.2. The bands tried: a bell at 1 kHz at half and twice the decay,
a low shelf at 300 Hz at half, a high shelf at 2 kHz at twice.

| Profile | Decay 0.3, 0.5, 0.7 (mean / worst) | With a decay band (mean / worst) | The whole tail (each decay) | Its measured time, s |
|---|---|---|---|---|
| `hall_concert` | 1 / 5 | 1 / 5 | +0, -1, -1 | 1.47, 3.49, 8.30 |
| `hall_cathedral` | 1 / 3 | 1 / 2 | +0, -1, -1 | 2.12, 4.94, 11.42 |
| `hall_arena` | 2 / 13 | 2 / 11 | -1, -4, -3 | 2.66, 5.67, 12.37 |
| `plate_classic` | 4 / 10 | 4 / 9 | -1, -1, -2 | 2.79, 5.23, 9.91 |
| `plate_224` | 2 / 6 | 2 / 4 | +2, +0, -1 | 2.49, 5.32, 11.28 |
| `plate_progenitor` | 2 / 5 | 2 / 5 | +3, +1, +0 | 3.06, 6.18, 12.62 |
| `room_medium` | 4 / 20 | 2 / 6 | -30, -1, -2 | 0.43, 0.86, 1.89 |
| `room_chamber` | 7 / 15 | 7 / 16 | -3, -5, -5 | 0.72, 1.65, 3.73 |
| `room_studio` | 6 / 17 | 5 / 13 | -45, -13, -3 | 0.27, 0.42, 0.79 |
| `spring_classic` | 1 / 4 | 3 / 14 | +6, +2, +3 | 1.09, 1.71, 2.67 |
| `spring_vintage` | 5 / 11 | 5 / 14 | +5, +7, +12 | 0.80, 1.25, 1.99 |
| `cloud` | 5 / 12 | 3 / 10 | +0, -4, +7 | 4.43, 11.12, 29.92 |
| `bloom` | 5 / 10 | 6 / 13 | +2, +5, +6 | 2.81, 6.33, 13.99 |
| `swell` | 2 / 7 | 3 / 9 | -2, -1, -2 | 0.96, 1.44, 2.21 |
| `shimmer` | 10 / 24 | 12 / 36 | +5, +2, +4 | 1.02, 1.79, 3.11 |
| `chorale` | 11 / 29 | 9 / 17 | -8, -15, -21 | 1.28, 2.12, 3.50 |
| `magneto` | 3 / 5 | 3 / 6 | +12, +10, +10 | 7.68, 11.82, 15.92 |
| `freeverb` | 2 / 5 | 3 / 15 | +10, +11, +11 | 0.48, 0.57, 0.70 |
| `random` | 4 / 20 | 4 / 16 | +3, +5, +4 | 0.71, 1.93, 5.46 |
| `velvet` | 1 / 4 | no bands | +0, +0, +0 | 2.12, 2.60, 3.08 |
| `ir` | 0 / 1 | no bands | +0, +0, +0 | 2.20, 2.70, 3.20 |
| `reflections` | 14 / 69 | no bands | +0, +0, +0 | 0.10, 0.10, 0.10 |
| `nonlinear` | 11 / 39 | no bands | +19, +20, +20 | 0.56, 0.87, 1.19 |

What is off, and why:

- **The rooms' overall at a short decay** (Studio, Medium at 0.3): the early
  reflections are most of the energy, and they last longer than the tail does.
- **Shimmer and Chorale**: the ladder is followed as power, with one delay for
  the whole voice. The highest octaves ring longer than told.
- **Below 125 Hz** a room has few modes, and errors reach 33 %.
- **Reflections and Non-Linear**: what they play isn't an exponential, so a
  slope fitted to it means little.

## What it costs while the bands move

The bands are designed on the audio thread: once at every block while one is
automated, and again every 32 frames while the decay ramps. The worst 64-frame
block (1333 µs at 48 kHz) with all eight bands' frequency and rate and the
overall rate moving at every block, µs, everything the reverb does included:

| Profile | worst | | Profile | worst |
| --- | --- | --- | --- | --- |
| `hall_concert` | 104 | | `spring_classic` | 94 |
| `hall_cathedral` | 114 | | `spring_vintage` | 102 |
| `hall_arena` | 127 | | `shimmer` | 147 |
| `plate_classic` | 34 | | `chorale` | 74 |
| `plate_224` | 27 | | `swell` | 68 |
| `plate_progenitor` | 32 | | `bloom` | 93 |
| `room_medium` | 146 | | `magneto` | 37 |
| `room_chamber` | 117 | | `freeverb` | 27 |
| `room_studio` | 122 | | `random` | 108 |
| `cloud` | 99 | | | |

`cargo run --release -p reverb-dsp --example reverb_costs -- --moving 64 profiles`
