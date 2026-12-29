//! Where a knob's value arc starts: its low end, or its middle.

use effect_face::Held;

use super::small;
use crate::PanelSurface;
use crate::view::changes;
use std::path::Path;
use std::sync::Arc;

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

/// A gain that goes further down than up (-48 to 6 dB) is two-sided too.
#[test]
fn every_factory_pros_two_sided_knob_draws_nothing_at_zero() {
    let factory = Path::new(env!("CARGO_MANIFEST_DIR")).join("../face-library/factory");
    let library = face_library::Library::open(vec![(factory, face_library::Origin::Factory)], effect_schemas::all());
    let mut uneven = Vec::new();
    let mut wrong = Vec::new();
    for schema in effect_schemas::all() {
        let Some(package) = library.pro(&schema.effect) else { continue };
        let mut panel = PanelSurface::new(Arc::clone(package));
        // The saturator's bands are made when they are first shown.
        let bands = Held::from([("mb_enabled".to_string(), 1.0)]);
        panel.show(&bands);
        for (address, arc) in panel.arcs() {
            let Some(control) = package.face.control(&address) else { continue };
            let (lo, hi) = control.range;
            let even = lo + hi == 0.0;
            if control.log || lo >= 0.0 || hi <= 0.0 || !(even || control.default.abs() < 1e-9) {
                continue;
            }
            if !even {
                uneven.push(address.clone());
            }
            let mut held = bands.clone();
            for change in package.face.edit(&address, 0.0).map(changes).expect("a value in its range") {
                change.apply(&mut held, &mut None);
            }
            panel.show(&held);
            if panel.scene_with(0.0, arc).node(arc).expect("the arc").visible {
                wrong.push(address);
            }
        }
    }
    assert!(uneven.len() >= 5, "the outputs of several effects, and a band's level: {uneven:?}");
    assert!(uneven.iter().any(|a| a.starts_with("sat/mb_level_")), "{uneven:?}");
    assert!(wrong.is_empty(), "drawn from the low end: {wrong:?}");
}
