# Third-party code and content

Code in this repository that came from another project, under that project's
licence, and content the apps ship that someone else made. Each ported file
also says so in its header, with the commit it came from and what was changed.

## ysfx and WDL's EEL2

- **What:** a JSFX host (ysfx) and the language JSFX are written in (EEL2,
  from Cockos' WDL), compiled to native code as REAPER compiles it. Session
  runs REAPER's JSFX effects with them (`jsfx-host`).
- **Licence:** ysfx, Apache License 2.0; WDL and EEL2, Cockos' zlib-style
  licence; the EEL2 x86-64 GAS port, its own (`sources/eel2-gas/LICENSE.txt`);
  dr_libs, public domain or MIT No Attribution. Each kept beside its code in
  [`features/engine/plugin-hosting/jsfx-host/ysfx/`](features/engine/plugin-hosting/jsfx-host/ysfx/).
- **Copyright:** ysfx, 2021 Jean Pierre Cimalando and contributors; WDL, 2005
  and later Cockos Incorporated.
- **Source:** <https://github.com/JoepVanlier/ysfx> at `5c3452fee` (2026-08-19),
  dr_libs at `f13cbcfd0`. Trimmed to what runs a JSFX without graphics, every
  file unchanged ([`FTS-PATCH.md`](features/engine/plugin-hosting/jsfx-host/ysfx/FTS-PATCH.md)).
- **Not here:** the JSFX. Session loads them from REAPER's Effects folder.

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
| `engine/kontakt_compressor.rs` | the Compressor in Enhanced mode; the Solid Bus Comp and its knob spline | `c432e5afd`, `06670bcb8`, `57032f49e` |
| `engine/kontakt_saturation.rs` | Saturation, Enhanced and Classic modes | `0d1abd138`, `2928f5687` |
| `engine/ksp_rand.rs` | KSP `random()` | `d3f7e1bb4` |
| `engine/resample.rs` | the Normal resampler; High and Ultra's windowed sincs | `46eab28de`, `09ccf3c7b` |
| `engine/tm2.rs` | Time Machine II | `af3e76604`, `f91081890` |
| `engine/kontakt_flex.rs` | the flexible envelope's stage law at its control rate; point routes | `ce0988ea7`, `7c3c77980`, `d3747195d` |
| `engine/helpers.rs` (`kontakt_offset_frames`) | a script's start offset in f32 | `d19bc0220` |
| `engine/inserts.rs` | the classic EQ band and its fused gain round trip; the volume law's negative intensity; the centred Key Position table | `6b09e303e`, `eb9e0f2e0`, `0c7df65da`, `6fdd16667` |
| `engine/mod.rs` (`stretch_ratio`) | TM2's speed law | `f91081890` |
| `engine/voice.rs` (`Voice::kontakt_fade_out`) | a script fade's law, a later fade taking over | `973579ac2` |

### Constants derived from Kontakt's binary

These constants were derived from measurement/inspection of Kontakt's binary
(Kontakt 8.7.1, macOS arm64) in the KONTRA fork, and ported as KONTRA has
them:

| Constants | Where | KONTRA commit |
|---|---|---|
| Saturation Enhanced's three 128-row tables (drive, make-up, wet) | `kontakt_saturation::ENHANCED` | `0d1abd138` |
| Saturation Classic's polynomial coefficients and identity window | `kontakt_saturation::Classic` | `2928f5687` |
| The control-rate AHDSR's attack curve (13.122363, 9.903488), 1.075/0.075 and 3/43 | `kontakt_ahdsr` | `ff7cc19c8` |
| The AHDSR knob laws `ATTACK_KNOB` (0x410ec3c2), `RELEASE_KNOB` (0x4116efe2) | `kontakt_ahdsr` | `c81bc2111`, `bd46b014d` |
| The flex curve knob's ratio breakpoints, the 5 ms first-stage wait, the ±1.05 release swing | `kontakt_flex` | `ce0988ea7` |
| The classic Limiter's 32-slot line, 33-frame peak, 0.91 and `1/(1 + y²/4)` gain curve | `kontakt_limiter` | `e747c01dd`, `c432e5afd` |
| The Compressor Enhanced's eight-segment curve (breaks and lines), 2513.2, 1778.3, 1.8, the ratio law (0.04, 0.13, 0.884) | `kontakt_compressor::Enhanced` | `c432e5afd` |
| The Solid Bus Comp's ratio, offset, attack and release tables, ln 0.8, log2/32 detector, and the 11 spline knots of its threshold (0x7d51790) and make-up (0x7d517e8) | `kontakt_compressor::BusComp`, `BUS_*_KNOTS` | `06670bcb8`, `57032f49e` |
| The windowed sinc tables' cutoffs and Kaiser betas (0.9/5.6, 1.03/9.0, 0.82/6.6) | `resample::sinc_tables` | `46eab28de` |
| The classic EQ's knob chain (468.7109, 6.156954, the fast log2/exp2 constants) | `inserts::bell` | `6b09e303e`, `eb9e0f2e0` |
| Time Machine II's speed law and score floor | `tm2`, `stretch_ratio` | `af3e76604`, `f91081890` |

## Salamander Grand Piano

- **What:** a Yamaha C5 recorded by Alexander Holm, sampled in minor thirds
  from A0 at 16 velocity layers. Keyflow plays charts on it.
- **Licence:** Creative Commons Attribution 3.0 Unported, a copy in
  [`licenses/CC-BY-3.0-Salamander-Grand-Piano.txt`](licenses/CC-BY-3.0-Salamander-Grand-Piano.txt).
  The attribution: *Salamander Grand Piano V3 by Alexander Holm, CC-BY 3.0,
  trimmed and re-encoded by FastTrackStudio.*
- **Copyright:** Alexander Holm (axeldenstore at gmail dot com).
- **Source:** <https://freepats.zenvoid.org/Piano/acoustic-grand-piano.html>,
  `SalamanderGrandPianoV3+20161209_44khz16bit.tar.xz`.
- **What's taken:** its 30 keys at five of the velocity layers (3, 7, 10, 13,
  16), each sample cut to its first six seconds with a half-second fade, as
  Ogg Vorbis (quality 0.5) in one `.signalpack` of 14 MB. No release or
  pedal samples. The pack isn't in this repository: it's made by
  `features/instruments/sampler/sampler-pack-builder/salamander/trim.py` and
  `sampler-bank`'s `sfz_to_signalpack` example, and installed at
  `<data>/FastTrackStudio/content/Salamander Grand.signalpack` (Keyflow's
  `KEYFLOW_PIANO` names another place).
