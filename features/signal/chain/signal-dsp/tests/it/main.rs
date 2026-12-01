//! `signal-dsp`'s integration tests, one binary (`cargo nextest run -p signal-dsp`).
//! Each module is the test file of its name: `cargo nextest run
//! -p signal-dsp -E 'test(/^<file>::/)'` runs one file's tests.
//! Written by `scripts/one-test-binary.py`: add a file to `tests/`, run it.

mod block_ports;
mod core;
mod keyed_dyn_eq;
mod keyed_reverb;
mod legacy_eq;
mod legacy_nam;
mod offline;
mod ports;
mod rescue_eq;
mod transient;
mod wet_and_off;
