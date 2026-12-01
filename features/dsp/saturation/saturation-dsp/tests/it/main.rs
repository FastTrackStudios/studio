//! `saturation-dsp`'s integration tests, one binary (`cargo nextest run -p saturation-dsp`).
//! Each module is the test file of its name: `cargo nextest run
//! -p saturation-dsp -E 'test(/^<file>::/)'` runs one file's tests.
//! Written by `scripts/one-test-binary.py`: add a file to `tests/`, run it.

mod bluebox;
mod bluebox_no_alloc;
mod deluxe;
mod gain_comp;
mod golden;
mod shaper_contract;
