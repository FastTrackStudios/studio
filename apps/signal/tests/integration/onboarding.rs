//! The first-run journey of `docs/onboarding/guitar-rig.md`: a fresh data
//! folder, the real app headless at 1280×800, then an iPad's 1180×820, driven by what is on screen
//! from the first open to the done moment (the guitar is heard through Clean, then through Crunch after one press),
//! on the deterministic test system (a `ManualClock`, the seeded
//! `Executor`, fake I/O). It records each step and the time and holds them
//! to the design's budget.
//!
//! TODO: every step is still a `todo` naming the gap in the way (the page's
//! gap list). Replace each with the real step, `journey.step(..)` after
//! driving the window, as its gap ships; the test passes when none is left.

use std::time::Duration;

use deterministic::{Budget, Executor, Journey};

/// The design's budget: steps to done, and time on the clock (reading time
/// modelled at 3 s a step).
const BUDGET: Budget = Budget {
    steps: 3,
    time: Duration::from_secs(120),
};

#[test]
#[ignore = "integration: Signal headless on a fresh data folder with a fake sound card"]
fn guitar_rig() {
    deterministic::check(1, |seed| {
        let executor = Executor::new(seed);
        let data = fresh_data_folder("guitar-rig", seed.0);
        let mut journey = Journey::new("guitar-rig", BUDGET, executor.clock());

        journey.todo(
            "open Signal on a fresh data folder: the rig screen, the factory profile, Plug in and play",
            "gap 10: Signal's window headless with a ManualClock and the fake sound card",
        );
        journey.todo("press Plug in and play", "gap 1: Plug in and play");
        journey.todo(
            "play for 2 s: input 2 picked by its level",
            "gap 2: the input strip with meters and auto-pick",
        );
        journey.todo("press switch 2, Crunch", "gap 6: the switch hint");

        // TODO: assert the done moment from the app's state, then:
        // journey.done("the guitar is heard through Clean, then through Crunch after one press");
        executor.run_until_parked();
        std::fs::remove_dir_all(&data).expect("the test's own data folder");
        journey.finish();
    });
}

/// An empty data folder of this run's own: no config, no account, nothing
/// remembered.
fn fresh_data_folder(journey: &str, seed: u64) -> std::path::PathBuf {
    let folder = std::env::temp_dir().join(format!("onboarding-{journey}-{}-{seed}", std::process::id()));
    // A folder left by a killed run of the same process id would hold its data.
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).expect("a temp folder");
    folder
}
