//! Keyflow's opt-in integration tests: whole-app runs from a clean first
//! launch (the style guide's one test program per app crate). Each is
//! `#[ignore = "integration: …"]`; `just test-onboarding` and
//! `just test-integration` run them.
//!
//! TODO: `apps/keyflow` isn't a crate yet (docs/apps.md, "Keyflow: the
//! chart app"). This file sits where its test program will be and is not
//! built until `apps/keyflow/Cargo.toml` exists; that manifest then names
//! `deterministic` as a dev-dependency (and Session's harness for
//! `band_member_follows_the_chart`).

// The program's modules sit in tests/integration/ (a file directly in tests/
// would be a test program of its own).
#[path = "integration/onboarding.rs"]
mod onboarding;
