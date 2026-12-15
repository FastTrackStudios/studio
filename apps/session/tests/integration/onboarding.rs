//! The first-run journey of `docs/onboarding/live-tracks.md`: a fresh data
//! folder, the real app headless at 1280×800, driven by what is on screen
//! from the first open to the done moment (Sunday's set of 5 songs saved to the account, its first song played with tracks and click),
//! on the deterministic test system (a `ManualClock`, the seeded
//! `Executor`, fake I/O). It records each step and the time and holds them
//! to the design's budget.
//!
//! TODO: every step is still a `todo` naming the gap in the way (the page's
//! gap list). Replace each with the real step, `journey.step(..)` after
//! driving the window, as its gap ships; the test passes when none is left.

use std::time::Duration;

use deterministic::{Budget, Executor, Journey};

/// The design's budget (4 steps to the first song, 9 to the saved set, and
/// 3 for each of the four other songs): steps to done, and time on the clock (reading time
/// modelled at 3 s a step).
const BUDGET: Budget = Budget {
    steps: 21,
    time: Duration::from_secs(900),
};

#[test]
#[ignore = "integration: the Session app headless on a fresh data folder, a fake sound card and Drive"]
fn live_tracks_for_church() {
    deterministic::check(1, |seed| {
        let executor = Executor::new(seed);
        let data = fresh_data_folder("live-tracks", seed.0);
        let mut journey = Journey::new("live-tracks", BUDGET, executor.clock());

        journey.todo(
            "open Session on a fresh data folder: the demo song, Play here, Start here",
            "gap 14: Harness takes a ClockRef and a data folder; gap 8: the demo song",
        );
        journey.todo("press Add your own song", "gap 9: Start here (features/ui/first-run)");
        journey.todo("drop the stems folder written by the test", "gap 5: drop a folder of stems");
        journey.todo("press Looks right on the 72 bpm · Ab · 6/8 card", "gap 6: the tempo and key card");
        journey.todo(
            "press Play: stems on outputs 1-2, the click on 3-4",
            "gap 3: a transport under the arrangement; gap 7: the guide on import",
        );
        journey.todo("add the four other songs the same way, three steps each", "gaps 5-7");
        journey.todo("press Make a set from these songs", "gap 10: a set handed to fasttrackstudio.app");
        journey.todo("press Save", "gap 10");
        journey.todo(
            "Sign in (the fake issuer)",
            "gap 11: device-local songs and sets moved into the account",
        );

        // TODO: assert the done moment from the app's state, then:
        // journey.done("Sunday's set of 5 songs saved to the account, its first song played with tracks and click");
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
