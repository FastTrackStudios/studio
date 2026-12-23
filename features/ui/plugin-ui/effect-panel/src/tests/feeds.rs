//! A feed reaches the face by its name, whatever the effect calls it: the
//! panel knows no effect's feeds.

use effect_face::Held;
use frame::embed::Recording;
use kurbo::Affine;

use super::small;
use crate::PanelSurface;

/// What the plot of `feed` draws after `values` came on it.
fn trace(feed: &str, values: &[f64]) -> Vec<String> {
    let mut panel = PanelSurface::new(small::plotting(&format!("plot-{feed}"), feed));
    panel.show(&Held::new());
    panel.feed(feed, values, 0.0);
    let scene = panel.scene(0.0);
    let mut nodes = scene.walk(scene.root).into_iter().filter_map(|n| scene.node(n));
    let trace = nodes.find(|n| n.name == "trace").expect("the trace");
    trace.fill_geometry.clone()
}

#[test]
fn a_curve_and_a_spectrum_draw_their_values() {
    for feed in ["tail_curve", "spectrum"] {
        let rising: Vec<f64> = (0..128).map(|i| f64::from(i) / 12.8).collect();
        let drawn = trace(feed, &rising);
        assert!(!drawn.is_empty(), "{feed} draws nothing");
        assert_ne!(drawn, trace(feed, &[5.0; 128]), "{feed}: its values");
    }
}

#[test]
fn a_feed_the_face_doesnt_show_is_nothing_to_draw() {
    let mut panel = PanelSurface::new(small::plotting("plot-other", "spectrum"));
    panel.show(&Held::new());
    panel.paint(&mut Recording::new(), Affine::IDENTITY, 0.0);
    panel.feed("tail_curve", &[1.0; 128], 10.0);
    panel.feed("no_such_feed", &[1.0], 10.0);
    assert!(!panel.needs_draw());
}
