//! What the compressor panel tells the accessibility tree.

use crate::ui::viz::{CompView, accessible};

#[test]
fn the_threshold_is_a_slider_where_its_line_is_drawn() {
    let view = CompView { threshold: -18.0, ratio: 4.0, knee: 6.0, gr_db: 3.2, on: true, ..CompView::default() };
    let shown = accessible(&view, (300.0, 120.0));
    assert_eq!(shown[0].label, "Compressor, ratio 4.0:1, knee 6.0 dB, gain reduction 3.2 dB");
    let threshold = &shown[1];
    assert_eq!((threshold.role, threshold.value.as_deref()), ("slider", Some("-18.0 dB")));
    let middle = threshold.bounds.y + threshold.bounds.height / 2.0;
    let drawn = crate::ui::comp_graph_svg::db_to_y(-18.0, 120.0);
    assert!((middle - drawn).abs() < 0.01, "its middle on the line, {middle} vs {drawn}");
    assert!(accessible(&view, (0.0, 0.0)).is_empty(), "not laid out yet: nothing");
}
