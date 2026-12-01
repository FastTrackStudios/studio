//! `session-text`'s integration tests, one binary (`cargo nextest run -p session-text`).
//! Each module is the test file of its name: `cargo nextest run
//! -p session-text -E 'test(/^<file>::/)'` runs one file's tests.
//! Written by `scripts/one-test-binary.py`: add a file to `tests/`, run it.

mod conformance;
mod old_session_sync;
