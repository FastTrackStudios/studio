//! The `tool` contract's promises, as tests any [`Tool`] can run: the
//! built-in tools, a theme's, a script's.
//!
//! A tool is checked through a [`Rig`]: the tool, a geometry it works over,
//! and one gesture it answers (the inputs that start and drive it, and the
//! one that finishes it).
//!
//! ```ignore
//! tool_conformance::suite!(MyRig::new); // MyRig::new() -> impl Rig
//! ```

use tool::{Geometry, Input, Out, Tool};

/// One tool under test.
pub trait Rig {
    type Tool: Tool;

    fn tool(&mut self) -> &mut Self::Tool;

    fn geometry(&self) -> Geometry;

    /// The inputs that start a gesture and move it along (a press, a move).
    fn start(&self) -> Vec<Input>;

    /// The input that finishes it (a release, Enter), committing.
    fn finish(&self) -> Input;
}

fn run<R: Rig>(rig: &mut R, inputs: &[Input]) -> Vec<Out<<R::Tool as Tool>::Action>> {
    let geometry = rig.geometry();
    inputs.iter().map(|input| rig.tool().input(&geometry, input)).collect()
}

/// What a tool draws comes from the geometry: asked twice with nothing in
/// between, it says the same marks.
pub fn marks_come_from_the_geometry<R: Rig>(mut rig: R) {
    let geometry = rig.geometry();
    let first = rig.tool().marks(&geometry);
    assert_eq!(
        rig.tool().marks(&geometry),
        first,
        "{}: the same marks for the same geometry",
        rig.tool().id()
    );
}

/// Nothing is written while a gesture runs: only a finish commits.
pub fn nothing_is_committed_until_the_gesture_finishes<R: Rig>(mut rig: R) {
    let inputs = rig.start();
    let outs = run(&mut rig, &inputs);
    assert!(
        !outs.iter().any(|out| matches!(out, Out::Commit(_))),
        "{}: committed before it finished",
        rig.tool().id()
    );
    let finish = rig.finish();
    let done = run(&mut rig, &[finish]);
    assert!(
        matches!(done.as_slice(), [Out::Commit(actions)] if !actions.is_empty()),
        "{}: the finish commits",
        rig.tool().id()
    );
}

/// A cancel leaves nothing: it says so, and what would have finished the
/// gesture commits nothing after it.
pub fn a_cancelled_gesture_commits_nothing<R: Rig>(mut rig: R) {
    let inputs = rig.start();
    run(&mut rig, &inputs);
    let cancelled = run(&mut rig, &[Input::Cancel]);
    assert!(
        matches!(cancelled.as_slice(), [Out::Cancel]),
        "{}: a cancel says so",
        rig.tool().id()
    );
    let finish = rig.finish();
    let after = run(&mut rig, &[finish]);
    assert!(
        !matches!(after.as_slice(), [Out::Commit(_)]),
        "{}: nothing to commit after a cancel",
        rig.tool().id()
    );
}

/// Once it has committed, the tool lets go: the same gesture's inputs
/// again start over, never adding to what was written.
pub fn a_committed_gesture_starts_over<R: Rig>(mut rig: R) {
    let (inputs, finish) = (rig.start(), rig.finish());
    run(&mut rig, &inputs);
    let first = run(&mut rig, std::slice::from_ref(&finish));
    run(&mut rig, &inputs);
    let second = run(&mut rig, &[finish]);
    assert!(
        matches!(first.as_slice(), [Out::Commit(_)]) && matches!(second.as_slice(), [Out::Commit(_)]),
        "{}: each gesture commits once",
        rig.tool().id()
    );
}

/// Each promise is a test in the crate that calls this.
#[macro_export]
macro_rules! suite {
    ($new:expr) => {
        /// The tool contract's promises (`tool-conformance`), one test each.
        #[allow(unused_imports)]
        mod conformance {
            use super::*;

            #[test]
            fn marks_come_from_the_geometry() {
                $crate::marks_come_from_the_geometry($new());
            }

            #[test]
            fn nothing_is_committed_until_the_gesture_finishes() {
                $crate::nothing_is_committed_until_the_gesture_finishes($new());
            }

            #[test]
            fn a_cancelled_gesture_commits_nothing() {
                $crate::a_cancelled_gesture_commits_nothing($new());
            }

            #[test]
            fn a_committed_gesture_starts_over() {
                $crate::a_committed_gesture_starts_over($new());
            }
        }
    };
}
