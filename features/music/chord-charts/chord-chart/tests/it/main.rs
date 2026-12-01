//! `chord-chart`'s integration tests, one binary (`cargo nextest run -p chord-chart`).
//! Each module is the test file of its name: `cargo nextest run
//! -p chord-chart -E 'test(/^<file>::/)'` runs one file's tests.
//! Written by `scripts/one-test-binary.py`: add a file to `tests/`, run it.

mod chart_settings;
mod chord_symbols;
mod lrc;
mod melody;
mod time_primitives;
mod transposition;
