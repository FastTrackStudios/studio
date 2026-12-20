# dynamics-dsp (comp, gate, limiter)

Build a compressor from model-specific controls, then give its prepared processor
to the audio callback:

```rust
use dynamics_dsp::comp::{CompressorConfig, Model, ProCControls, ProcessSpec};
let controls = ProCControls::default();
let prepared = CompressorConfig::new(Model::ProC(controls))
    .prepare(ProcessSpec::new(48_000.0, 512)?)?;
let mut processor = prepared.processor();
processor.process_stereo(&mut left, &mut right)?;
let reduction_db = processor.gain_reduction_db();
```

## Unified component model

Every compressor model runs on the shared `components::Compressor<D, G, E, C>`
pipeline (`LevelDetector`, `GainComputer`, `Envelope`, `Coloration`). There is
no separate legacy engine path.

- `Model::Generic(GenericControls)` — hard-knee feed-forward compressor with a
  peak detector (`PeakDetector`, `HardKnee`, `AttackRelease`, `Transparent`).
- `Model::La2aGray(La2aControls)` — measured optical unit with native Peak
  Reduction / Gain positions (`La2aGainComputer` + `OptoCell`).
- `Model::ProC(ProCControls)` — Studio’s Pro-C-style compressor uses
  `PeakRmsDetector`, `DynamicsCurve`, `AdaptiveEnvelope`, and `CharacterStage`:
  - **12 data-driven styles** (`Clean`, `Classic`, `Opto`, `Vocal`, `Mastering`,
    `Bus`, `Punch`, `Pumping`, `Versatile`, `Smash`, `Upward`, `TTM`) via
    `styles::StyleSpec`.
  - **4 modes + adjustable soft knee**: downward compression, upward compression,
    downward expansion, upward expansion, ratio up to `∞:1`, and range limit.
  - **Envelope**: attack, hold, release, program-dependent auto-release (crest
    factor + depth), and optical two-stage tail.
  - **Lookahead (0–20 ms)** with exact sample latency and dry-path delay
    compensation.
  - **Oversampling (Off / 2x / 4x / 8x)** via linear-phase 23-tap Kaiser
    polyphase halfband filters (`oversample::StereoOversampler`) with exact
    reported base-rate latency (`0 / 11 / 17 / 20` samples).
  - **Detection & routing**: peak/RMS blend, stereo link (`0–100%`, Mid-Only,
    Side-Only), Mid/Side processing, sidechain EQ (HP, LP, 6-band parametric)
    with audition, external sidechain input, and ducking.
  - **Colour & output**: 7 ADAA character modes (`Tape`, `Tube`, `Trans`,
    `Bright`, `Cubic`, `Clip`, `Asym`), Pro-C-style auto-gain, dry/wet mix,
    and input/output gain.

## Real-time contract

- All dynamic storage (lookahead delay ring up to 20 ms and oversampling
  scratch buffers up to 8x) is allocated once at prepare / processor-construction
  time (`Config → Prepared → Processor`).
- `apply(&prepared)`, `reset()`, `process_stereo`, and
  `process_stereo_with_sidechain` perform zero heap allocations, locks, or
  syscalls. The allocation tests count heap operations during processing and control changes.
- Continuous gain and curve controls are smoothed per sample, including
  slope transitions to and from `ratio = ∞`.
- `CompChain` is a thin host facade over `CompressorProcessor` that supports
  5 ms crossfading between `Model::ProC` and override models such as
  `Model::La2aGray`.

## LA-2A measured fit

The LA-2A sources retain the measured static surface and release-trajectory
tests (`tests/capture_release.rs`, `tests/fixtures/la2a_release.csv`). End-to-end
1 kHz trajectory error is below 0.9 dB at 48 kHz and verified at 96 kHz.

Verify with `cargo test -p dynamics-dsp` and `cargo clippy -p dynamics-dsp --lib`.
