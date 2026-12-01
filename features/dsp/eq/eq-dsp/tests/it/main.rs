//! `eq-dsp`'s integration tests, one binary (`cargo nextest run -p eq-dsp`).
//! Each module is the test file of its name: `cargo nextest run
//! -p eq-dsp -E 'test(/^<file>::/)'` runs one file's tests.
//! Written by `scripts/one-test-binary.py`: add a file to `tests/`, run it.

mod api;
mod bandpass;
mod contract;
mod engine;
mod golden;
mod model;
mod old_studio_tolerances;
mod overheads_preset;
mod shelf_probe;
