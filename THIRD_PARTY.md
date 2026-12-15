# Third-party code

Code in this repository that came from another project, under that project's
licence. Each ported file also says so in its header, with the commit it came
from and what was changed.

## KONTRA

- **What:** an open sampler that plays Kontakt instruments; its fork worked out
  how Kontakt 8.7.1's engine behaves (envelopes, fades, effects, interpolation)
  and measured each law against Kontakt renders.
- **Licence:** Apache License 2.0, a copy in
  [`licenses/Apache-2.0-KONTRA.txt`](licenses/Apache-2.0-KONTRA.txt).
- **Copyright** (from KONTRA's `NOTICE`): Copyright 2026 Matari Audio;
  Copyright 2026 DerpcatMusic and contributors.
- **Source:** <https://github.com/FastTrackStudios/kontra> (the fork), branch
  `local/inspect-vars` and its parents, commits on the history from local
  `main` (`1624f88a0`) to `c9718edcb`. A header cites the commit on
  `local/inspect-vars`.
- **Not ported:** nothing derived from KONTRA's `vendor/ni-file`, which carries
  no licence. Only the laws of the engine and DSP crates (`crates/dsp/*`,
  `crates/engine/*`, the numbers in `crates/format/kontakt/src/laws*`).

Ported into `features/instruments/sampler/sampler-dsp/src/`, each changed to
fit Studio's engine:

| File | What | KONTRA commit |
|---|---|---|
| `engine/kontakt_ahdsr.rs` | the control-rate AHDSR, AHD-only, the voice ending on zero steps, step counts in f32; envelope time routes (`routed_steps`, `ReleaseRoutes`) | `ff7cc19c8`, `058a365b1`, `ea82a47a4`, `c81bc2111`, `980aebf7e`, `bd46b014d` |
| `engine/kontakt_limiter.rs` | the classic Limiter | `e747c01dd`, `c432e5afd` |
| `engine/kontakt_saturation.rs` | Saturation, Enhanced and Classic modes | `0d1abd138`, `2928f5687` |
| `engine/ksp_rand.rs` | KSP `random()` | `d3f7e1bb4` |
| `engine/resample.rs` | the Normal resampler; High and Ultra's windowed sincs | `46eab28de`, `09ccf3c7b` |
| `engine/tm2.rs` | Time Machine II | `af3e76604`, `f91081890` |
| `engine/kontakt_flex.rs` | the flexible envelope's stage law at its control rate; point routes | `ce0988ea7`, `7c3c77980`, `d3747195d` |
| `engine/helpers.rs` (`kontakt_offset_frames`) | a script's start offset in f32 | `d19bc0220` |
| `engine/inserts.rs` | the classic EQ band and its fused gain round trip; the volume law's negative intensity; the centred Key Position table | `6b09e303e`, `eb9e0f2e0`, `0c7df65da`, `6fdd16667` |
| `engine/mod.rs` (`stretch_ratio`) | TM2's speed law | `f91081890` |
| `engine/voice.rs` (`Voice::kontakt_fade_out`) | a script fade's law, a later fade taking over | `973579ac2` |

Some constants in these files were read out of Kontakt's binary by KONTRA's
authors (the saturation tables; the AHDSR knob constants `ATTACK_KNOB`,
`RELEASE_KNOB`; the flex curve knob's breakpoints in `kontakt_flex::curve_ratio`).
The ports keep them as KONTRA has them.
