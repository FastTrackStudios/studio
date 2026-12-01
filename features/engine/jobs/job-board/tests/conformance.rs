//! The engine's jobs keep the contract's promises, and other threads see
//! a cancel at once.

use std::sync::Arc;

use job_board::EngineJobs;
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
