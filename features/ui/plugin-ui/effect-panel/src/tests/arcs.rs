//! Where a knob's value arc starts: its low end, or its middle.

use effect_face::Held;

use super::small;
use crate::PanelSurface;

/// The arc drawn on the knob at `address` with `id` at `value` (its outline;
/// `None` when it has no length).
fn arc(address: &str, id: &str, value: f64) -> Option<Vec<String>> {
    let mut panel = PanelSurface::new(small::package("arcs", &small::BENCH_LOOK));
    panel.show(&Held::from([(id.to_string(), value)]));
    let scene = panel.scene(0.0);
    let find = |from, name: &str| {
        let mut nodes = scene.walk(from).into_iter().filter_map(|n| scene.node(n));
        nodes.find(|n| n.name == name).expect("a node by that name")
    };
    let arc = find(find(scene.root, address).id, "arc");
    arc.visible.then(|| arc.fill_geometry.clone())
}

#[test]
fn a_gains_arc_starts_in_the_middle_and_a_drives_at_the_low_end() {
    // -12 to 12 dB about 0.
    let gain = |value| arc("tone/gain", "gain", value);
    // 0 to 10, at 2 to start with.
    let drive = |value| arc("tone/drive", "drive", value);
    assert_eq!(gain(0.0), None);
    assert_eq!(drive(0.0), None);
    // Down from the middle is the drive's lower half.
    assert_eq!(gain(-12.0), drive(5.0));
    let up = gain(12.0).expect("the upper half");
    assert_ne!(Some(&up), drive(5.0).as_ref());
    assert_ne!(Some(&up), drive(10.0).as_ref());
}
