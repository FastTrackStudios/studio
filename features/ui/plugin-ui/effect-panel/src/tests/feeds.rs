//! A feed reaches the face by its name, whatever the effect calls it: the
//! panel knows no effect's feeds.

use std::sync::Arc;

use effect_face::Held;
use frame::document::proto::{NodeId, NodeKind, PaintKind};
use frame::embed::Recording;
use frame::surface::proto::{Control, SlotRole, Source};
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

/// The controls that show a highest level.
fn highest(panel: &PanelSurface) -> impl Iterator<Item = &Control> {
    let controls = panel.runtime().surface().controls.values();
    controls.filter(|c| c.hold.as_ref().is_some_and(|hold| !hold.lowest))
}

/// What they show at `t`: the number, and whether it stands in the warning
/// colour.
fn said(panel: &mut PanelSurface, t: f64) -> Vec<(String, bool)> {
    panel.paint(&mut Recording::new(), Affine::IDENTITY, t);
    let scene = panel.scene(t);
    let number = |control: &Control| {
        let value = control.slots.iter().find(|s| s.role == SlotRole::Value).expect("its number");
        let node = scene.node(NodeId(value.node))?;
        let NodeKind::Text(text) = &node.kind else { return None };
        let PaintKind::Solid { color } = &node.fills.first()?.kind else {
            return None;
        };
        let warns = [(color.r, 255.0), (color.g, 188.0), (color.b, 113.0)];
        Some((text.characters.clone(), warns.iter().all(|(is, of)| (is * 255.0 - of).abs() < 1.0)))
    };
    highest(panel).filter_map(number).collect()
}

#[test]
fn the_highest_level_says_silence_and_what_is_over() {
    let library = super::library();
    for effect in [
        "saturation",
        "comp",
        "eq",
        "limiter",
        "gate",
        "reverb",
        "delay",
        "modulation",
        "cab",
    ] {
        let package = crate::view::shown(&library, effect, None).expect("a look");
        let mut panel = PanelSurface::new(Arc::clone(package));
        panel.show(&Held::new());
        let feeds: Vec<&str> = highest(&panel)
            .filter_map(|c| match &c.binding.as_ref()?.source {
                Source::Stream { id, .. } => package.face.meters().find(|(address, _)| *address == id.0),
                _ => None,
            })
            .map(|(_, feed)| feed)
            .collect();
        let mut reads = |level: f64, t: f64| {
            for feed in &feeds {
                panel.feed(feed, &[level, level], t);
            }
            let mut says = said(&mut panel, t);
            says.dedup();
            assert_eq!(says.len(), 1, "{effect} at {t}: {says:?}");
            says.remove(0)
        };
        let plain = |number: &str| (number.to_string(), false);
        assert_eq!(reads(-120.0, 0.0), plain("−∞"), "{effect}");
        assert_eq!(reads(-6.0, 100.0), plain("−6.0"), "{effect}");
        assert_eq!(reads(1.7, 200.0), ("+1.7".to_string(), true), "{effect}");
        assert_eq!(reads(-20.0, 2_000.0), ("+1.7".to_string(), true), "{effect}: held");
        assert_eq!(reads(-20.0, 10_000.0), plain("−20.0"), "{effect}: let go");
        assert_eq!(reads(0.0, 20_000.0), plain("0.0"), "{effect}: at 0 dB is not over it");
    }
}
