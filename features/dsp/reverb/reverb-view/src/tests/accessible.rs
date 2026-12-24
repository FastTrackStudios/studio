//! What the reverb panel tells the accessibility tree.

use crate::ui::viz::{ReverbView, accessible};

#[test]
fn the_space_is_summed_up_over_the_whole_panel() {
    let view = ReverbView {
        decay: 2.4,
        predelay: 0.02,
        damp: 0.5,
        mix: 0.3,
        on: false,
        ..ReverbView::default()
    };
    let shown = accessible(&view, (300.0, 100.0));
    assert_eq!(shown.len(), 1);
    assert!(
        shown[0]
            .label
            .ends_with("reverb, decay 2.40 s, pre-delay 20 ms, damping 50%, mix 30%, bypassed"),
        "{}",
        shown[0].label
    );
    assert_eq!((shown[0].bounds.width, shown[0].bounds.height), (300.0, 100.0));
    assert!(accessible(&view, (0.0, 0.0)).is_empty(), "not laid out yet: nothing");
}
