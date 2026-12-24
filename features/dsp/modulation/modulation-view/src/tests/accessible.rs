//! What the modulation panel tells the accessibility tree.

use crate::ui::viz::{Engine, ModView, accessible};

#[test]
fn the_engine_is_summed_up_over_the_whole_panel() {
    let view = ModView {
        engine: Engine::Chorus,
        rate: 0.8,
        depth: 0.5,
        mix: 0.4,
        on: true,
        ..ModView::default()
    };
    let shown = accessible(&view, (300.0, 100.0));
    assert_eq!(
        shown.iter().map(|child| child.label.as_str()).collect::<Vec<_>>(),
        ["Chorus, rate 0.80 Hz, depth 50%, mix 40%"]
    );
    assert!(accessible(&view, (0.0, 0.0)).is_empty(), "not laid out yet: nothing");
}
