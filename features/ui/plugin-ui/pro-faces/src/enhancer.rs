//! Parallel bass return, with the two spectra on the same low-frequency scale.
use crate::Pro;
use crate::kit::{self, ACCENT, AMBER, GROUND, Sheet};
use frame::document::proto::{NodeId, Size, TextAlign};
use frame::surface::kit::{Place, draw};
use frame::surface::proto::Binding;
use frame::surface::widgets::Builder;

const NS: &str = "bass";
const W: f64 = 1000.;
const H: f64 = 468.;

pub fn enhancer() -> Pro {
    let mut sheet = Sheet::new(NS, bass_enhancer::parameters());
    let scene = plugin_faces::face::canvas("Bass Enhancer", |b, root| build(b, root, &mut sheet));
    Pro {
        effect: "bass-enhancer",
        name: "Bass Enhancer",
        description: "Low harmonics in parallel with the original signal.",
        schema: effect_schemas::BASS_ENHANCER_VERSION,
        scene: plugin_faces::face::stable_ids(scene, "fts.bass-enhancer.pro"),
        size: (W, H),
        sizes: Vec::new(),
        controls: sheet.controls,
        views: sheet.views,
        meters: vec![
            ("bass/dry".into(), "spectrum_input".into()),
            ("bass/wet".into(), "spectrum_wet".into()),
        ],
        files: Vec::new(),
        power: Some("bass/on".into()),
    }
}

fn build(b: &mut Builder<'_>, root: NodeId, sheet: &mut Sheet) {
    if let Some(n) = b.scene.node_mut(root) {
        n.size = Size { width: W, height: H };
    }
    let mut ground = draw::frame("Pro", 0., 0., W, H);
    ground.fills = vec![draw::solid(GROUND)];
    let page = b.add(root, ground);
    kit::label(b, page, "BASS ENHANCER", (18., 16., 162.), 12., ACCENT, TextAlign::Left);
    kit::segments(b, sheet, page, "key", (188., 10., 240., 28.), &["Freq", "Note", "MIDI"]);
    kit::segments(b, sheet, page, "slope", (444., 10., 222., 28.), &[]);
    kit::toggle(b, sheet, page, "oversampling", "Oversample", (686., 10., 132., 28.));
    kit::toggle(b, sheet, page, "solo", "Solo", (826., 10., 88., 28.));
    kit::power(b, page, "bass/on", (930., 10., 58., 28.));
    for (x, name, feed, color) in [(12., "DRY", "bass/dry", ACCENT), (504., "HARMONICS", "bass/wet", AMBER)] {
        kit::label(b, page, name, (x + 6., 58., 140.), 10., color, TextAlign::Left);
        let spectrum = Place::new(name).size(484.).bind(Binding::stream(feed)).options(&[
            "h=174",
            "f_max=808",
            "floor=-90",
            "ceiling=0",
            &format!("color={color}"),
        ]);
        let id = frame::surface::kit::place(b, page, "viz.spectrum", &spectrum).expect("spectrum");
        kit::move_to(b, id, x, 78.);
    }
    let row = kit::section(b, page, "Tone", (12., 260., 976., 196.));
    for (i, (id, label)) in [
        ("focus", "Focus"),
        ("note", "Note"),
        ("harmonics", "Harmonics"),
        ("boost", "Boost"),
        ("range", "Octaves"),
        ("mono", "Mono"),
        ("pre_delay", "Delay"),
        ("input", "Input"),
        ("output", "Output"),
    ]
    .iter()
    .enumerate()
    {
        kit::knob(
            b,
            sheet,
            row,
            id,
            label,
            (55. + 108. * i as f64, 80.),
            if matches!(*id, "harmonics" | "boost") { 62. } else { 50. },
        );
    }
    kit::toggle(b, sheet, row, "power", "Process", (14., 151., 108., 30.));
    kit::toggle(b, sheet, row, "bypass", "Bypass", (854., 151., 108., 30.));
}
