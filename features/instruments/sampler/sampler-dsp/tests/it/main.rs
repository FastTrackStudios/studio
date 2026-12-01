//! `sampler-dsp`'s integration tests, one binary (`cargo nextest run -p sampler-dsp`).
//! Each module is the test file of its name: `cargo nextest run
//! -p sampler-dsp -E 'test(/^<file>::/)'` runs one file's tests.
//! Written by `scripts/one-test-binary.py`: add a file to `tests/`, run it.

mod aiff_decode;
mod aiff_real;
mod css_parse;
mod drumkit_parse;
mod mm2_parse;
mod orchestral_parse;
mod pack_dump;
mod probe_mics;
mod retag_verify;
mod stylus_parse;
mod tagging_metadata;
mod wavetable_parse;
mod zonemap_parse;
