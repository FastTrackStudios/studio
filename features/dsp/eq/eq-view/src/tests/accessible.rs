//! What the EQ graph tells the accessibility tree.

use crate::ui::eq_graph_model::{EqBand, EqBandShape, GraphConfig, InteractionState};
use crate::ui::eq_graph_painter::accessible;

#[test]
fn each_band_is_a_slider_on_its_node() {
    let band = |index, frequency, gain, shape| EqBand {
        index,
        used: true,
        enabled: true,
        frequency,
        gain,
        q: 0.71,
        shape,
        ..EqBand::default()
    };
    let bands = [
        EqBand {
            name: "Honk".into(),
            ..band(2, 1200.0, 3.0, EqBandShape::Bell)
        },
        EqBand {
            enabled: false,
            ..band(0, 80.0, 0.0, EqBandShape::LowCut)
        },
        EqBand {
            used: false,
            ..band(5, 5000.0, 0.0, EqBandShape::Bell)
        },
    ];
    // Painted at 800 by 400 device pixels, twice CSS: 400 by 200.
    let cfg = GraphConfig {
        rect_w: 800.0,
        rect_h: 400.0,
        scale: 2.0,
        ..GraphConfig::default()
    };
    let interaction = InteractionState {
        selected_bands: vec![2],
        ..InteractionState::default()
    };
    let shown = accessible(&bands, &cfg, &interaction);
    let labels: Vec<&str> = shown.iter().map(|child| child.label.as_str()).collect();
    assert_eq!(
        labels,
        [
            "EQ graph, 2 bands",
            "Band 3 Honk, bell, 1.2 kHz, +3.0 dB, Q 0.71",
            "Band 1, low cut, 80 Hz, +0.0 dB, Q 0.71, off"
        ],
        "the unused slot isn't drawn"
    );
    let honk = &shown[1];
    assert_eq!(
        (honk.role, honk.value.as_deref(), honk.selected),
        ("slider", Some("+3.0 dB"), Some(true))
    );
    assert_eq!((shown[0].bounds.width, shown[0].bounds.height), (400.0, 200.0), "in CSS pixels");
    // Its middle where the node is drawn: 0 dB the middle, +3 dB of the
    // range's ±r above it.
    let middle_y = honk.bounds.y + honk.bounds.height / 2.0;
    let wanted = (1.0 - (3.0 + cfg.db_range) / (2.0 * cfg.db_range)) * 200.0;
    assert!((middle_y - wanted).abs() < 0.01, "{middle_y} vs {wanted}");
    assert!(
        accessible(&bands, &GraphConfig::default(), &interaction).is_empty(),
        "not painted yet: nothing"
    );
}
