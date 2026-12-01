//! `chord-chart-view`'s integration tests, one binary (`cargo nextest run -p chord-chart-view`).
//! Each module is the test file of its name: `cargo nextest run
//! -p chord-chart-view -E 'test(/^<file>::/)'` runs one file's tests.
//! Written by `scripts/one-test-binary.py`: add a file to `tests/`, run it.

mod fence_integration;
mod native_caret_probe;
mod native_input;
mod view_smoke;
