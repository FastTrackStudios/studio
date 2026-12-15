//! The first-run journey of `docs/onboarding/light-show.md`: a fresh data
//! folder, the real app headless at 1280×800, driven by what is on screen
//! from the first open to the done moment (the fake Art-Net node receives the song's show on universe 1, the sections followed),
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
    steps: 9,
    time: Duration::from_secs(1200),
};

#[test]
#[ignore = "integration: Ignition headless on a fresh data folder, fake DMX out and a synthetic song"]
fn light_show() {
    deterministic::check(1, |seed| {
        let executor = Executor::new(seed);
        let data = fresh_data_folder("light-show", seed.0);
        let mut journey = Journey::new("light-show", BUDGET, executor.clock());

        journey.todo(
            "open Ignition on a fresh data folder: the demo song on the starter rig, own clock",
            "gap 11: the harness takes a ClockRef and fake DMX out; gap 2: a starter rig and demo song",
        );
        journey.todo("press Bring your song", "gap 3: Bring your song");
        journey.todo("drop the synthetic 60 s song", "gap 3");
        journey.todo("press Looks right on the three sections", "gap 3");
        journey.todo(
            "press Play: the busk's show follows the sections",
            "gap 4: a show generated from sections and hits",
        );
        journey.todo("press Keep this show", "gap 4");
        journey.todo("press Add fixtures: 6 generic RGB PARs from address 1", "gap 5: Add fixtures");
        journey.todo(
            "press Send to my lights: the fake node found by its Art-Net poll",
            "gap 6: DMX node discovery",
        );
        journey.todo("press Yes: they lit in order", "gap 7: the address check");

        // TODO: assert the done moment from the app's state, then:
        // journey.done("the fake Art-Net node receives the song's show on universe 1, the sections followed");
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
