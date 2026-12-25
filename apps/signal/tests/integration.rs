//! The app's one test program (the style guide's one test program per app
//! crate): the binary has no library, so its tests are modules here, and
//! those that run the built program (`env!("CARGO_BIN_EXE_signal")`) can
//! only be here. The opt-in whole-app runs from a clean first launch are
//! `#[ignore = "integration: …"]`; `just test-onboarding` and
//! `just test-integration` run them.

// The program's modules sit in tests/integration/ (a file directly in tests/
// would be a test program of its own).
#[path = "integration/common/mod.rs"]
mod common;

#[path = "integration/blocks.rs"]
mod blocks;
#[path = "integration/browser.rs"]
mod browser;
#[path = "integration/cues.rs"]
mod cues;
#[path = "integration/faces.rs"]
mod faces;
#[path = "integration/follow.rs"]
mod follow;
#[path = "integration/ipad.rs"]
mod ipad;
#[path = "integration/live.rs"]
mod live;
#[path = "integration/loading.rs"]
mod loading;
// `signal mcp`, the agents' side: a desktop's (the `agent` feature).
#[cfg(feature = "agent")]
#[path = "integration/mcp.rs"]
mod mcp;
#[path = "integration/navigation.rs"]
mod navigation;
#[path = "integration/onboarding.rs"]
mod onboarding;
#[path = "integration/plugin_editor.rs"]
mod plugin_editor;
#[path = "integration/recital_plan.rs"]
mod recital_plan;
#[path = "integration/setlists.rs"]
mod setlists;
#[path = "integration/sizes.rs"]
mod sizes;
#[path = "integration/strip.rs"]
mod strip;
#[path = "integration/tabs.rs"]
mod tabs;
#[cfg(feature = "agent")]
#[path = "integration/window_mcp.rs"]
mod window_mcp;
