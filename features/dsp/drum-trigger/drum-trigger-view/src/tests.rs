#[cfg(feature = "trigger-native")]
mod parameters;

/// A press on the threshold line (or near it) takes it; anywhere else, not.
#[test]
fn a_press_near_the_threshold_line_grabs_it_and_nowhere_else() {
    use crate::ui::trigger_waveform_svg::{THRESHOLD_GRAB_PX, grabs_threshold};
    assert!(grabs_threshold(100.0, 100.0));
    assert!(grabs_threshold(100.0 + THRESHOLD_GRAB_PX - 1.0, 100.0));
    assert!(!grabs_threshold(100.0 + THRESHOLD_GRAB_PX + 1.0, 100.0));
    assert!(!grabs_threshold(100.0 - THRESHOLD_GRAB_PX - 1.0, 100.0));
}
