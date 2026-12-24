//! The app's one test program (the style guide's one test program per app
//! crate): the binary has no library, so its tests are modules here, and
//! those that run the built program (`env!("CARGO_BIN_EXE_ignition")`) can
//! only be here. The opt-in whole-app runs from a clean first launch are
//! `#[ignore = "integration: …"]`; `just test-onboarding` and
//! `just test-integration` run them.

// The program's modules sit in tests/integration/ (a file directly in tests/
// would be a test program of its own). badge, home and seek run Studio's
// in-process harness (`--features showcase`).
#[cfg(feature = "showcase")]
#[path = "integration/badge.rs"]
mod badge;
#[path = "integration/busk.rs"]
mod busk;
#[path = "integration/devices.rs"]
mod devices;
#[cfg(feature = "showcase")]
#[path = "integration/home.rs"]
mod home;
#[path = "integration/mcp.rs"]
mod mcp;
#[path = "integration/onboarding.rs"]
mod onboarding;
#[path = "integration/own_clock.rs"]
mod own_clock;
#[path = "integration/recital.rs"]
mod recital;
#[cfg(feature = "showcase")]
#[path = "integration/seek.rs"]
mod seek;
#[path = "integration/show.rs"]
mod show;
#[path = "integration/signal_follows.rs"]
mod signal_follows;

/// The showcase tests launch Ignition in this process, each pointing
/// `STUDIO_LAUNCHER_FOLLOW` at its own place to start: one at a time, as
/// when each was a program of its own.
#[cfg(feature = "showcase")]
fn one_launch_at_a_time() -> std::sync::MutexGuard<'static, ()> {
    static TURN: std::sync::Mutex<()> = std::sync::Mutex::new(());
    TURN.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Where the app, started with `HOME` at `home` and `XDG_DATA_HOME` at
/// `xdg_data`, keeps the lights' link's pass: `<data>/studio/` of the
/// platform's data folder (`dirs::data_dir`), which macOS keeps under
/// `HOME` whatever `XDG_DATA_HOME` says.
fn lights_link_pass(home: &std::path::Path, xdg_data: &std::path::Path) -> std::path::PathBuf {
    let data = if cfg!(target_os = "macos") {
        home.join("Library/Application Support")
    } else {
        xdg_data.to_path_buf()
    };
    data.join("studio/lights-link.pass")
}
