//! `clap-extensions`'s integration tests, one binary (`cargo nextest run -p clap-extensions`).
//! Each module is the test file of its name: `cargo nextest run
//! -p clap-extensions -E 'test(/^<file>::/)'` runs one file's tests.
//! Written by `scripts/one-test-binary.py`: add a file to `tests/`, run it.

mod automation_roundtrip;
mod roundtrip;
mod timeline_roundtrip;
