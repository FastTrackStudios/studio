//! What the delay panel tells the accessibility tree.

use crate::ui::viz::{DelayView, Tap, accessible};

#[test]
fn each_tap_is_named_where_it_lands() {
    let view = DelayView {
        taps: vec![
            Tap {
                at: 0.375,
                level: 0.5,
                pan: -0.3,
            },
            Tap {
                at: 0.75,
                level: 0.25,
                pan: 0.0,
            },
            Tap {
                at: 9.0,
                level: 0.1,
                pan: 0.0,
            },
        ],
        window: 1.5,
        mix: 0.3,
        on: true,
        ..DelayView::default()
    };
    let shown = accessible(&view, (300.0, 100.0));
    let labels: Vec<&str> = shown.iter().map(|child| child.label.as_str()).collect();
    assert_eq!(
        labels[1..],
        ["Tap 1, 375 ms, -6.0 dB, L 30", "Tap 2, 750 ms, -12.0 dB, C"],
        "the tap past the window isn't drawn"
    );
    assert!(labels[0].ends_with("delay, 3 taps, mix 30%"), "{}", labels[0]);
    let first = &shown[1];
    assert_eq!(
        (first.bounds.x, first.bounds.width),
        (72.0, 6.0),
        "a quarter of the way along, centred on it"
    );
    assert_eq!(first.parent, Some(shown[0].key));
    assert!(accessible(&view, (0.0, 0.0)).is_empty(), "not laid out yet: nothing");
}
