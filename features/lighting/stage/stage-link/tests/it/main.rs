//! stage-link's one test binary: Studio's side of the viewer against a
//! stand-in viewer, which is this binary run again ([`stand_in`]). Every
//! wait is bounded and on a condition, never a clock.

mod viewer;

/// Run as a test, nothing; run by the viewer's keeper (its variables set),
/// a stand-in viewer until its socket closes.
#[test]
fn stand_in() {
    if stage_link::fake::serve_from_env() {
        std::process::exit(0);
    }
}
