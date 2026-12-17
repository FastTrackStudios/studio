//! The app's one test program (the style guide's one test program per app
//! crate): the binary has no library, so its tests are modules here, and
//! those that run the built program (`env!("CARGO_BIN_EXE_session")`) can
//! only be here. The opt-in whole-app runs from a clean first launch are
//! `#[ignore = "integration: …"]`; `just test-onboarding` and
//! `just test-integration` run them.

// The program's modules sit in tests/integration/ (a file directly in tests/
// would be a test program of its own).
#[path = "integration/follow.rs"]
mod follow;
#[path = "integration/mcp.rs"]
mod mcp;
#[path = "integration/onboarding.rs"]
mod onboarding;
