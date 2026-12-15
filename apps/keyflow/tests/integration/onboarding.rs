//! Keyflow's two first-run journeys (`docs/onboarding/rehearsal-charts.md`
//! and `docs/onboarding/band-member.md`), each from a fresh data folder to
//! its done moment on the deterministic test system (a `ManualClock`, the
//! seeded `Executor`, fake I/O), recording the steps and the time against
//! the design's budget.
//!
//! TODO: every step is still a `todo` naming the gap in the way (the
//! journey page's gap list). Replace each with the real step,
//! `journey.step(..)` after driving the window, as its gap ships; a test
//! passes when none is left.

use std::time::Duration;

use deterministic::{Budget, Conditions, Delay, Executor, Journey, Link, Loss};

/// The sender's 7 steps and the musician's 1, reading time at 3 s a step
/// and typing at 0.2 s a character.
const REHEARSAL: Budget = Budget {
    steps: 8,
    time: Duration::from_secs(600),
};

/// Two taps, under 30 seconds.
const FOLLOW: Budget = Budget {
    steps: 2,
    time: Duration::from_secs(30),
};

#[test]
#[ignore = "integration: Keyflow headless on a fresh data folder, a fake Drive and issuer"]
fn rehearsal_charts() {
    deterministic::check(1, |seed| {
        let executor = Executor::new(seed);
        let data = fresh_data_folder("rehearsal-charts", seed.0);
        let mut journey = Journey::new("rehearsal-charts", REHEARSAL, executor.clock());

        journey.todo(
            "open Keyflow on a fresh data folder: the chart set list and the demo set",
            "gap 1: apps/keyflow; gap 13: Keyflow headless",
        );
        journey.todo("press New chart set", "gap 2: chart sets");
        journey.todo("paste five titles, press Add", "gap 6: paste a list of titles");
        journey.todo(
            "press Parts, toggle off the parts not needed",
            "gap 3: parts and the per-part preview",
        );
        journey.todo("press Share", "gap 4: share a part by link");
        journey.todo("Sign in (the fake issuer)", "gap 2: saved in the vault on sign-in");
        journey.todo("press Copy all: six part links", "gap 4");
        journey.todo(
            "as a second person on a fresh data folder, open the Bass link: song 1's bass chart in Ab",
            "gap 4: the part link's guest view",
        );

        // TODO: assert the done moment from the app's state, then:
        // journey.done("the Bass link shows song 1's bass chart in Ab, signed out");
        executor.run_until_parked();
        std::fs::remove_dir_all(&data).expect("the test's own data folder");
        journey.finish();
    });
}

#[test]
#[ignore = "integration: Session playing headless and Keyflow headless on fresh data folders, joined over a deterministic link"]
fn band_member_follows_the_chart() {
    deterministic::check(1, |seed| {
        let executor = Executor::new(seed);
        let session_data = fresh_data_folder("band-member-session", seed.0);
        let keyflow_data = fresh_data_folder("band-member-keyflow", seed.0);
        // The LAN between the leader's Session and the band member's phone:
        // 20-60 ms each way and a twentieth of the frames lost, from the seed.
        let lan = Conditions {
            delay: Delay::between(Duration::from_millis(20), Duration::from_millis(60)).expect("a valid delay"),
            loss: Loss::percent(5).expect("a valid loss"),
        };
        let mut to_keyflow: Link<Vec<u8>> = Link::new(executor.clock(), seed.fork(1), lan);
        let mut to_session: Link<Vec<u8>> = Link::new(executor.clock(), seed.fork(2), lan);
        let mut journey = Journey::new("band-member", FOLLOW, executor.clock());

        journey.todo(
            "Session opens the made-up set and plays song 1 (the leader, not a step)",
            "gap 10: two apps on one ManualClock in one test",
        );
        journey.todo(
            "Keyflow opens on a fresh data folder: '<set> is playing · Follow'",
            "gap 1: apps/keyflow; gap 3: Session advertises on the LAN",
        );
        journey.todo("press Follow", "gap 2: Keyflow follows the shared transport");
        journey.todo(
            "press Bass: song 1's bass chart, the current bar marked",
            "gap 4: the part picker; gap 5: the chart's playhead",
        );
        journey.todo(
            "the clock runs two sections; Session jumps to the chorus; the chart jumps within 200 ms",
            "gap 5",
        );
        journey.todo("the link drops for 2 s; the chart keeps moving and re-locks", "gap 2");

        // TODO: carry the session's frames over the two links each frame, then
        // assert the marked bar is within one bar of Session's position at
        // every second of the clock, and:
        // journey.done("the Bass chart follows Session's playback");
        assert!(
            to_keyflow.receive_all().is_empty() && to_session.receive_all().is_empty(),
            "nothing sent yet"
        );
        executor.run_until_parked();
        std::fs::remove_dir_all(&session_data).expect("the test's own data folder");
        std::fs::remove_dir_all(&keyflow_data).expect("the test's own data folder");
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
