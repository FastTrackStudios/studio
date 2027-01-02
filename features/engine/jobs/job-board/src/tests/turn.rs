//! A job's turn to begin, on a paused board and a running one.

use std::time::Duration;

use jobs::Jobs as _;

use crate::{EngineJobs, Turn};

/// Longer than any test takes: only a hang reaches it.
const LONG: Duration = Duration::from_secs(60);

#[test]
fn with_nothing_paused_it_begins_at_once() {
    let jobs = EngineJobs::new();
    let job = jobs.start("Listening".into(), 0, true);
    assert_eq!(jobs.turn(job, LONG), Turn::Begins);
}

#[test]
fn a_board_that_stays_paused_says_so_and_keeps_the_job() {
    let jobs = EngineJobs::new();
    let job = jobs.start("Listening".into(), 0, true);
    jobs.pause(true);
    assert_eq!(jobs.turn(job, Duration::ZERO), Turn::StillPaused);
    assert_eq!(jobs.list().len(), 1);
}

#[test]
fn it_begins_when_the_board_goes_on_and_ends_when_it_is_stopped() {
    for (stops, comes_to) in [(false, Turn::Begins), (true, Turn::Cancelled)] {
        let jobs = EngineJobs::new();
        let job = jobs.start("Listening".into(), 0, true);
        jobs.pause(true);
        let waiting = jobs.clone();
        let waited = std::thread::spawn(move || waiting.turn(job, LONG));
        if stops {
            jobs.cancel(job).unwrap();
        } else {
            jobs.pause(false);
        }
        assert_eq!(waited.join().unwrap(), comes_to);
    }
}
