//! `sampler-bank`'s integration tests, one binary (`cargo nextest run -p sampler-bank`).
//! Each module is the test file of its name: `cargo nextest run
//! -p sampler-bank -E 'test(/^<file>::/)'` runs one file's tests.
//! Written by `scripts/one-test-binary.py`: add a file to `tests/`, run it.

mod document_mode;
mod document_player;
mod load_pack;
