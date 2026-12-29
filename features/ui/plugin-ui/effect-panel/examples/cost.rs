//! `cost <package folder> [frames]`: what one frame of a panel costs while its feeds move.
use effect_panel::PanelSurface;
use frame::embed::PanelLayer;
use std::sync::Arc;
use std::time::Instant;
fn main() {
    let args: Vec<String> = std::env::args().collect();
    let read = face_library::read_package(args[1].as_ref(), face_library::Origin::Factory, &effect_schemas::all());
    let package = read.into_iter().find_map(Result::ok).expect("a package");
    let mut panel = PanelSurface::new(Arc::new(package));
    let mut held = effect_face::Held::new();
    if let Ok(text) = std::env::var("HELD") {
        for pair in text.split_whitespace() {
            let (k, v) = pair.split_once('=').unwrap();
            held.insert(k.into(), v.parse().unwrap());
        }
    }
    panel.show(&held);
    let frames: usize = args.get(2).map_or(400, |n| n.parse().unwrap());
    let spectrum = |k: usize| {
        (0..480)
            .map(|i| -40.0 + (i as f64 * 0.3 + k as f64 * 0.05).sin() * 12.0 - i as f64 * 0.05)
            .collect::<Vec<f64>>()
    };
    let mut each = Vec::new();
    let (mut fed, mut painted, mut commands, mut asked) = (0.0, 0.0, 0, 0);
    for k in 0..frames {
        let t = 16.0 * k as f64;
        let at = Instant::now();
        panel.feed("spectrum", &spectrum(k), t);
        panel.feed("spectrum_input", &spectrum(k + 9), t);
        for (feed, floor) in [("input_trace", -20.0), ("output_trace", -26.0), ("gain_reduction_trace", -6.0)] {
            let trace: Vec<f64> = (0..480).map(|i| floor + ((i + k) as f64 * 0.21).sin() * 5.0).collect();
            panel.feed(feed, &trace, t);
        }
        panel.feed("gain_reduction", &[-5.0 + (k as f64 * 0.3).sin()], t);
        panel.feed("input", &[-14.0 + (k as f64 * 0.4).sin()], t);
        panel.feed("output", &[-12.0 + (k as f64).sin(), -13.5], t);
        for band in 1..=24 {
            let on = held.get(&format!("dynrange_{band}")).is_some_and(|r| *r != 0.0);
            let moves = if on {
                -3.0 + (k as f64 * 0.17 + band as f64).sin() * 2.0
            } else {
                0.0
            };
            panel.feed(&format!("band_gain_{band}"), &[moves], t);
            panel.feed(&format!("band_trigger_{band}"), &[-40.0 + (k as f64 * 0.23).sin() * 9.0], t);
        }
        panel.poll(t);
        let mid = Instant::now();
        let mut scene = anyrender::Scene::new();
        // Only the layers that ask, as a window does.
        for layer in [PanelLayer::Under, PanelLayer::Moving, PanelLayer::Over] {
            if panel.layer_needs_draw(layer, t) {
                asked += 1;
                panel.paint_layer(layer, &mut frame::embed::AnyRender(&mut scene), kurbo::Affine::IDENTITY, t);
            }
        }
        let end = Instant::now();
        commands = scene.commands.len();
        if k > 20 {
            fed += (mid - at).as_secs_f64();
            painted += (end - mid).as_secs_f64();
            each.push((end - at).as_secs_f64() * 1e3);
        }
    }
    each.sort_by(f64::total_cmp);
    let n = each.len();
    println!(
        "p50 {:.2} ms, p95 {:.2} ms; feed {:.2}, paint {:.2}; {commands} commands, {asked} layers",
        each[n / 2],
        each[n * 95 / 100],
        fed / n as f64 * 1e3,
        painted / n as f64 * 1e3
    );
}
