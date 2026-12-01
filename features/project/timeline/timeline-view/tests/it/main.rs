//! `timeline-view`'s integration tests, one binary (`cargo nextest run -p timeline-view`).
//! Each module is the test file of its name: `cargo nextest run
//! -p timeline-view -E 'test(/^<file>::/)'` runs one file's tests.
//! Written by `scripts/one-test-binary.py`: add a file to `tests/`, run it.

mod gestures;
mod render;
mod themes;
mod waveforms;
