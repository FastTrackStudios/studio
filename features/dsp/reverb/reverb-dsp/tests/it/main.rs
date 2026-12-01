//! `reverb-dsp`'s integration tests, one binary (`cargo nextest run -p reverb-dsp`).
//! Each module is the test file of its name: `cargo nextest run
//! -p reverb-dsp -E 'test(/^<file>::/)'` runs one file's tests.
//! Written by `scripts/one-test-binary.py`: add a file to `tests/`, run it.

// The counting allocator the tests' `assert_no_alloc` reads: once per
// binary, counting only on the thread that asks.
dsp_core::install_counting_allocator!();

mod cloud_character;
mod conv_mod;
mod engine_params;
mod generator_params;
mod golden;
mod impulse_params;
mod in_place;
mod ir_metrics;
mod ir_samples;
mod pattern_lanes;
mod reverb;
mod reverb_block;
mod reverb_keyed;
mod reverb_reset;
mod stability;
mod true_stereo;
mod voice_params;
