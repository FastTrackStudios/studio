//! Panels made ahead: there to take, made again once taken, and of the look
//! as it was last read.

use std::sync::Arc;

use super::small::{BENCH_LOOK, package};
use crate::ahead::Ahead;

/// Until `ready`, 10 s at most (a loaded machine).
fn until(ready: impl Fn() -> bool) {
    let start = std::time::Instant::now();
    while !ready() {
        assert!(start.elapsed().as_secs() < 10, "never made");
        std::thread::yield_now();
    }
}

#[test]
fn a_panel_taken_is_the_looks_own_and_the_next_is_made() {
    let ahead = Ahead::default();
    let look = package("ahead", &BENCH_LOOK);
    assert!(!ahead.is_ready(&look));
    let first = ahead.take(&look);
    assert!(Arc::ptr_eq(first.package(), &look), "made at once when none is there");
    until(|| ahead.is_ready(&look));
    let second = ahead.take(&look);
    assert_eq!(second.size(), first.size());
    until(|| ahead.is_ready(&look));
}

#[test]
fn a_look_read_again_replaces_the_one_made_before() {
    let ahead = Ahead::default();
    let (before, after) = (package("ahead-before", &BENCH_LOOK), package("ahead-after", &BENCH_LOOK));
    ahead.make(&before);
    until(|| ahead.is_ready(&before));
    ahead.make(&after);
    until(|| ahead.is_ready(&after));
    assert!(!ahead.is_ready(&before));
}
