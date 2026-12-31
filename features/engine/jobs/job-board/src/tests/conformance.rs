//! The engine's jobs keep the contract's promises, and other threads see
//! a cancel at once.

use std::sync::Arc;

use crate::EngineJobs;
use jobs::Jobs as _;

jobs_conformance::suite!(EngineJobs::new);

#[test]
fn work_on_another_thread_sees_a_cancel() {
    let jobs = Arc::new(EngineJobs::new());
    let id = jobs.start("Rendering".into(), 10, true);
    let (asked, done) = (std::sync::mpsc::channel(), std::sync::mpsc::channel());
    let worker = {
        let jobs = jobs.clone();
        std::thread::spawn(move || {
            let mut blocks = 0;
            asked.1.recv().unwrap();
            while !jobs.is_cancelled(id) {
                blocks += 1;
            }
            jobs.finish(id);
            done.0.send(blocks).unwrap();
        })
    };
    jobs.cancel(id).unwrap();
    asked.0.send(()).unwrap();
    assert_eq!(done.1.recv().unwrap(), 0, "the cancel was seen before the first block");
    worker.join().unwrap();
    assert!(jobs.list().is_empty());
}

#[test]
fn work_waits_while_the_board_is_paused_and_can_still_be_cancelled() {
    use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
    let jobs = EngineJobs::new();
    let (goes_on, stopped) = (jobs.start("One".into(), 2, true), jobs.start("Two".into(), 2, true));
    let let_go = Arc::new(AtomicBool::new(false));
    jobs.pause(true);
    assert!(jobs.is_paused());
    let worker = |id| {
        let (jobs, let_go) = (jobs.clone(), let_go.clone());
        std::thread::spawn(move || {
            let cancelled = jobs.is_cancelled(id);
            (cancelled, let_go.load(SeqCst))
        })
    };
    let (one, two) = (worker(goes_on), worker(stopped));
    jobs.cancel(stopped).unwrap();
    assert_eq!(two.join().unwrap(), (true, false), "a cancel is heard while the rest waits");
    let_go.store(true, SeqCst);
    jobs.pause(false);
    assert_eq!(one.join().unwrap(), (false, true), "it waited till the board went on");
}
