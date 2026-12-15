//! The app's opt-in integration tests: whole-app runs from a clean
//! first launch (the style guide's one test program per app crate).
//! Each is `#[ignore = "integration: …"]`; `just test-onboarding` and
//! `just test-integration` run them.

mod onboarding;
