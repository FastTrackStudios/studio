//! `cost <package folder> [frames]`: what one frame of a panel costs while its feeds move.
//! `LAYERS=<folder>`: each of its layers as a picture there too, and what is in it: what is
//! in `moving.png` is drawn with every reading.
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
    let slow_moves = std::env::var_os("SLOW").is_some();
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
        // A saturator's: how it bends the sound and how far that goes, as a whole and in bands.
        let sways = |every: f64, off: usize| (k as f64 / every + off as f64).sin();
        for (of, n) in std::iter::once((String::new(), 0)).chain((1..=6).map(|n| (format!("_band_{n}"), n))) {
            let drive = 3.0 + 0.2 * sways(9.0, n);
            let transfer: Vec<f64> = (0..=64).map(|i| (drive * (f64::from(i) / 32.0 - 1.0)).tanh()).collect();
            let far = 0.6 + 0.3 * sways(7.0, n);
            panel.feed(&format!("transfer{of}"), &transfer, t);
            panel.feed(&format!("reach{of}"), &[far, (-far * drive).tanh(), (far * drive).tanh()], t);
            let harmonics: Vec<f64> = (0..7).map(|h| 0.4 + 0.3 * sways(5.0, n + h)).collect();
            panel.feed(&format!("harmonics{of}"), &harmonics, t);
        }
        for n in 1..=6 {
            panel.feed(&format!("band_input_{n}"), &[-20.0 + 8.0 * sways(6.0, n)], t);
            panel.feed(&format!("band_drive_{n}"), &[0.6], t);
        }
        // A modulation's: a light going round once in two seconds, and its
        // slow movement (`SLOW`) in 128 steps of ten.
        let phase = (t / 2000.0).fract();
        let lines: Vec<f64> = (0..8)
            .map(|line| ((phase + f64::from(line) / 8.0) * std::f64::consts::TAU).sin() * 0.2 + 0.6)
            .collect();
        panel.feed("motion_light", &[phase, 1.0, 0.0, 0.0], t);
        panel.feed("motion_now", &lines, t);
        let slow = if slow_moves {
            (t / 10_000.0 * 128.0).floor() / 128.0 % 1.0
        } else {
            0.0
        };
        panel.feed("motion_moment", &[phase, slow, phase], t);
        panel.feed("motion_slow", &[slow], t);
        let heard: Vec<f64> = (0..240).map(|i| 0.5 + ((i + k) as f64 * 0.1).sin() * 0.2).collect();
        panel.feed("motion_heard", &heard, t);
        // A drum trigger's: a hit every sixth of a second.
        let hit = |i: usize| ((i + k) % 40 < 2).then_some((i + k) / 40 % 5);
        let hits = |none: f64, of: &dyn Fn(usize) -> f64| (0..480).map(|i| hit(i).map_or(none, of)).collect::<Vec<f64>>();
        panel.feed("hit_levels", &hits(-120.0, &|n| -4.0 - 3.0 * n as f64), t);
        panel.feed("hit_velocities", &hits(0.0, &|n| 120.0 - 13.0 * n as f64), t);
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
    if let Ok(folder) = std::env::var("LAYERS") {
        let t = 16.0 * frames as f64;
        for (layer, name) in [
            (PanelLayer::Under, "under"),
            (PanelLayer::Moving, "moving"),
            (PanelLayer::Over, "over"),
        ] {
            let mut scene = anyrender::Scene::new();
            panel.paint_layer(layer, &mut frame::embed::AnyRender(&mut scene), kurbo::Affine::IDENTITY, t);
            let (mut strokes, mut fills, mut texts, mut points) = (0, 0, 0, 0);
            for command in &scene.commands {
                match command {
                    anyrender::recording::RenderCommand::Stroke(c) => (strokes, points) = (strokes + 1, points + c.shape.elements().len()),
                    anyrender::recording::RenderCommand::Fill(c) => (fills, points) = (fills + 1, points + c.shape.elements().len()),
                    anyrender::recording::RenderCommand::GlyphRun(_) => texts += 1,
                    _ => {}
                }
            }
            println!("{name}: {strokes} strokes, {fills} fills, {texts} texts, {points} points");
            let (w, h) = panel.size();
            let mut raster = frame::embed::cpu::Rasterizer::new();
            let ground = frame::embed::cpu::STRIP_GROUND;
            let picture = raster.render(w as u32, h as u32, 1.0, ground, |c, at| panel.paint_layer(layer, c, at, t));
            picture.save_png(format!("{folder}/{name}.png")).expect("a picture");
        }
    }
}
