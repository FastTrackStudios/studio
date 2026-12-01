//! `tempo-detect`'s integration tests, one binary (`cargo nextest run -p tempo-detect`).
//! Each module is the test file of its name: `cargo nextest run
//! -p tempo-detect -E 'test(/^<file>::/)'` runs one file's tests.
//! Written by `scripts/one-test-binary.py`: add a file to `tests/`, run it.

mod reference_set;
mod synthetic;
