//! `editing-engine`'s integration tests, one binary (`cargo nextest run -p editing-engine`).
//! Each module is the test file of its name: `cargo nextest run
//! -p editing-engine -E 'test(/^<file>::/)'` runs one file's tests.
//! Written by `scripts/one-test-binary.py`: add a file to `tests/`, run it.

mod comps;
mod conformance;
mod support;
mod workflow;
mod written;
