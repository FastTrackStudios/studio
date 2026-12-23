//! Keyflow's opt-in integration tests: whole-app runs from a clean first
//! launch (the style guide's one test program per app crate). Each is
//! `#[ignore = "integration: …"]`; `just test-onboarding` and
//! `just test-integration` run them.
//!
//! Both journeys are still all `todo` steps: nothing here drives the app
//! yet. `band_member_follows_the_chart` will need Session's harness as a
//! dev-dependency beside `deterministic`.

// The program's modules sit in tests/integration/ (a file directly in tests/
// would be a test program of its own).
#[path = "integration/onboarding.rs"]
mod onboarding;
