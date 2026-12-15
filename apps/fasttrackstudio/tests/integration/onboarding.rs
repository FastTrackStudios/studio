//! The first-run journey of `docs/onboarding/rehearsal-charts.md`: a fresh data
//! folder, the real app headless at 1280×800, driven by what is on screen
//! from the first open to the done moment (the bassist opened their own part (song 1's bass chart in Ab) from a link, signed out),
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
    steps: 8,
    time: Duration::from_secs(600),
};

#[test]
#[ignore = "integration: the hub's pages headless on a fresh account, a fake Drive and issuer"]
fn rehearsal_charts() {
    deterministic::check(1, |seed| {
        let executor = Executor::new(seed);
        let data = fresh_data_folder("rehearsal-charts", seed.0);
        let mut journey = Journey::new("rehearsal-charts", BUDGET, executor.clock());

        journey.todo(
            "open fasttrackstudio.app on a fresh data folder: the empty setlist list and the demo set",
            "gap 2: the hub opens signed out; gap 12: the hub in a headless harness",
        );
        journey.todo("press A rehearsal with charts", "gap 6: What's this set for?");
        journey.todo("paste five titles, press Add", "gap 7: paste a list of titles");
        journey.todo(
            "press Next: people, fill the eight seats",
            "gap 8: per-seat preview from part-charts",
        );
        journey.todo("press Send", "gap 4: setlist-send on a lineup screen");
        journey.todo("Sign in (the fake issuer)", "gap 2");
        journey.todo("copy the group's message: eight links", "gap 4");
        journey.todo(
            "as a second person on a fresh data folder, open the bassist's link",
            "gap 3: a part link opens the hub's guest view",
        );

        // TODO: assert the done moment from the app's state, then:
        // journey.done("the bassist opened their own part (song 1's bass chart in Ab) from a link, signed out");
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
