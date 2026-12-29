//! `picture <package folder> <out.png> [scale] [click x,y]…`
//! (`PLACE=tablet` or `strip`: the drawing for that place.)
use effect_panel::PanelSurface;
use std::sync::Arc;
fn main() {
    let args: Vec<String> = std::env::args().collect();
    let read = face_library::read_package(args[1].as_ref(), face_library::Origin::Factory, &effect_schemas::all());
    let place = std::env::var("PLACE").ok().map(|p| match p.as_str() {
        "tablet" => effect_face::Place::Tablet,
        "strip" => effect_face::Place::Strip,
        _ => panic!("PLACE is tablet or strip"),
    });
    let mut panel = None;
    for r in read {
        match r {
            Ok(p) => panel = Some(PanelSurface::new(Arc::new(p).at(place))),
            Err(e) => {
                eprintln!("{e:#?}");
                std::process::exit(1)
            }
        }
    }
    let mut panel = panel.unwrap();
    let mut held = effect_face::Held::new();
    if let Ok(text) = std::env::var("HELD") {
        for pair in text.split_whitespace() {
            let (k, v) = pair.split_once('=').unwrap();
            held.insert(k.into(), v.parse().unwrap());
        }
    }
    panel.show(&held);
    if let Ok(text) = std::env::var("HOST") {
        let (track, preset) = text.split_once('|').unwrap();
        panel.show_host(Some(&effect_panel::HostBar {
            track: track.into(),
            preset: preset.into(),
            on_b: false,
        }));
    }
    // A chord's harmonics over a falling floor, as fine as the EQ's feed.
    let spectrum = |lift: f64| {
        (0..480)
            .map(|i| {
                let hz = 20.0 * 1000f64.powf(i as f64 / 479.0);
                let floor = -46.0 - 9.0 * (hz / 200.0).log2().max(0.0) - 10.0 * (90.0 / hz).log2().max(0.0)
                    + (i as f64 * 1.7).sin() * 1.6
                    + (i as f64 * 0.61).sin() * 2.2;
                let tones = [82.4, 123.5, 164.8, 246.9, 329.6]
                    .iter()
                    .flat_map(|f0| (1..40).map(move |h| (f0 * f64::from(h), f64::from(h))));
                let peak = tones
                    .map(|(f, h)| -14.0 - 11.0 * h.log2() - ((hz / f).log2() * 60.0).powi(2))
                    .fold(floor, f64::max);
                peak + lift * (-((hz / 3000.0).log2() / 1.2).powi(2)).exp()
            })
            .collect::<Vec<f64>>()
    };
    // A groove, as the compressor traces it: a hit every half beat over a
    // sung line, 6 dB taken from what is over the threshold.
    let point = |i: usize| {
        let s = i as f64 * 7.2 / 480.0;
        let hit = |every: f64, off: f64, peak: f64, fall: f64| peak - (s + every - off).rem_euclid(every) * fall;
        let level = hit(0.5, 0.0, -5.0, 90.0)
            .max(hit(1.0, 0.25, -9.0, 60.0))
            .max(-24.0 + 5.0 * (s * 2.1).sin() + 2.0 * (s * 31.0).sin() * (s * 7.0).cos());
        let over = (level + 24.0).max(0.0);
        (level, -over * 0.55)
    };
    let of = |f: fn((f64, f64)) -> f64| (0..480).map(|i| f(point(i))).collect::<Vec<f64>>();
    let beats: Vec<f64> = (0..480)
        .map(|i| {
            if i % 32 != 0 {
                0.0
            } else if i % 128 == 0 {
                2.0
            } else {
                1.0
            }
        })
        .collect();
    // A delay's repeats of a sound at -7 dB, as the held values ask for:
    // `REPEATS="<ms left> <ms right> <feedback %>"`.
    let repeats: Option<Vec<f64>> = std::env::var("REPEATS").ok().map(|text| {
        let asked: Vec<f64> = text.split_whitespace().map(|n| n.parse().unwrap()).collect();
        let fall = 20.0 * (asked[2] / 100.0).max(1e-6).log10();
        (0..delay::live::REPEATS)
            .flat_map(|i| {
                let n = i as f64;
                let level = (n - 1.0).max(0.0) * fall;
                // The sound comes and goes: every other repeat is louder.
                let lit = if i % 2 == 0 { -7.0 } else { -13.0 };
                if level < -48.0 {
                    return [-1.0, -1.0, delay::live::SILENT_DB, delay::live::SILENT_DB, lit, lit, 0.0, 0.0];
                }
                [n * asked[0], n * asked[1], level, level, lit, lit - 1.5, n, 0.0]
            })
            .collect()
    });
    // What a loop with its low and high cuts does to a repeat.
    let looped: Vec<f64> = (0..480)
        .map(|i| {
            let hz = 20.0 * 1000f64.powf(f64::from(i) / 479.0);
            -10.0 * (1.0 + (140.0 / hz).powi(4)).log10() - 10.0 * (1.0 + (hz / 5200.0).powi(4)).log10()
        })
        .collect();
    // A reverb's tail: `TAIL="<s in the lows> <s in the highs>"`, a dip or a
    // rise wherever a decay band is on, and a sung line it dies after.
    let tail: Option<(f64, f64)> = std::env::var("TAIL").ok().map(|text| {
        let (low, high) = text.split_once(' ').unwrap();
        (low.parse().unwrap(), high.parse().unwrap())
    });
    let rings = |bands: bool| -> Vec<f64> {
        let (low, high) = tail.unwrap_or((2.0, 1.0));
        let value = |id: &str, n: usize, or: f64| held.get(&reverb::band_id(id, n)).copied().unwrap_or(or);
        (0..480)
            .map(|i| {
                let hz = 20.0 * 1000f64.powf(f64::from(i) / 479.0);
                let part = 1.0 / (1.0 + (hz / 2600.0).powf(1.4));
                let plain = high * (low / high).powf(part) * (1.0 - 0.25 / (1.0 + (hz / 70.0).powi(2)));
                let of = |n: usize| {
                    let (f, q) = (value(reverb::id::DECAY_FREQ, n, 1000.0), value(reverb::id::DECAY_Q, n, 1.0));
                    value(reverb::id::DECAY_RATE, n, 0.0) / (1.0 + ((hz / f).log2() * q * 2.0).powi(2))
                };
                let gain: f64 = if bands { (0..reverb::DECAY_BANDS).map(of).sum() } else { 0.0 };
                plain * 10f64.powf(gain / 20.0)
            })
            .collect()
    };
    let (rings, plain) = (rings(true), rings(false));
    // A saturator's: a bend that leans to one side, as hard as it is driven.
    let bent = |drive: f64| -> [Vec<f64>; 3] {
        let k = 1.0 + 7.0 * drive;
        let curve = |x: f64| {
            let y = (x * k + 0.12 * drive * k).tanh() - (0.12 * drive * k).tanh();
            if x < 0.0 { y * (1.0 - 0.2 * drive) } else { y }
        };
        let most = curve(1.0).max(-curve(-1.0));
        let transfer = (0..=64).map(|i| curve(f64::from(i) / 32.0 - 1.0) / most).collect();
        let far = 0.72;
        let harmonics = (2..=8).map(|h| {
            let odd = h % 2 == 1;
            (drive * if odd { 1.5 } else { 0.8 } * 2.2 / f64::from(h)).min(1.0)
        });
        [transfer, vec![far, curve(-far) / most, curve(far) / most], harmonics.collect()]
    };
    let drive = |id: &str| held.get(id).copied().unwrap_or(0.35);
    let mut t = 0.0;
    // Before the clicks, and again after them: what a click opens has heard
    // nothing yet.
    let play = |panel: &mut PanelSurface, t: &mut f64| {
        for _ in 0..if tail.is_some() { 420 } else { 30 } {
            let now = *t;
            if let Some((low, high)) = tail {
                let sung = -16.0 * ((now / 1000.0 * 1.9).sin() * 0.5 + 0.5) - 10.0 * ((now / 1000.0 * 0.7).sin() * 0.5 + 0.5);
                let wet: Vec<f64> = spectrum(-2.0).iter().map(|db| db + sung - 6.0).collect();
                panel.feed("tail_span", &[0.3, 12.0], now);
                panel.feed("tail_plain", &plain, now);
                panel.feed("tail_curve", &rings, now);
                panel.feed("tail_seconds", &[(low * high).sqrt()], now);
                panel.feed("wet", &[-15.0, -17.0], now);
                panel.feed("spectrum_wet", &wet, now);
            }
            panel.feed("spectrum", &spectrum(6.0), now);
            panel.feed("spectrum_input", &spectrum(0.0), now);
            panel.feed("output", &[-12.0, -13.5], now);
            panel.feed("input_trace", &of(|p| p.0), now);
            panel.feed("output_trace", &of(|p| p.0 + p.1), now);
            panel.feed("gain_reduction_trace", &of(|p| p.1), now);
            panel.feed("beat_trace", &beats, now);
            panel.feed("input", &[-10.0], now);
            if let Some(repeats) = &repeats {
                panel.feed("repeats", repeats, now);
                panel.feed("loop_left", &looped, now);
                panel.feed("loop_right", &looped, now);
                panel.feed("wet", &[-15.0, -17.0], now);
                panel.feed("spectrum_wet", &spectrum(-4.0), now);
            }
            panel.feed("gain_reduction", &[-4.7], now);
            panel.feed("spectrum_sidechain", &spectrum(3.0), now);
            for n in 1..=6 {
                panel.feed(&format!("band_reduction_{n}"), &[-f64::from(n) * 2.0], now);
            }
            let mut shape = |of: String, drive: f64| {
                for (name, values) in ["transfer", "reach", "harmonics"].iter().zip(bent(drive)) {
                    panel.feed(&format!("{name}{of}"), &values, now);
                }
            };
            shape(String::new(), drive("drive"));
            for n in 1..=6 {
                shape(format!("_band_{n}"), drive(&format!("mb_drive_{n}")));
            }
            for n in 1..=6 {
                panel.feed(&format!("band_input_{n}"), &[-11.0 - 3.0 * f64::from(n)], now);
                panel.feed(&format!("band_drive_{n}"), &[drive(&format!("mb_drive_{n}"))], now);
            }
            for n in 1..=8 {
                let beat = (now / 536.0 / f64::from(n)).fract();
                panel.feed(&format!("source_{n}"), &[(beat * std::f64::consts::TAU).sin() * 0.8], now);
                panel.feed(&format!("source_phase_{n}"), &[beat], now);
                panel.feed(&format!("source_input_{n}"), &[-8.0 - 40.0 * beat], now);
                panel.feed(&format!("slot_{n}"), &[(beat * std::f64::consts::TAU).sin() * 0.3], now);
            }
            for n in 1..=24 {
                let gain = if n == 5 {
                    -4.4
                } else {
                    held.get(&format!("gain_{n}")).copied().unwrap_or(0.0)
                };
                panel.feed(&format!("band_gain_{n}"), &[gain], now);
                panel.feed(&format!("band_trigger_{n}"), &[-24.0], now);
            }
            *t += 16.0;
            panel.poll(*t);
        }
    };
    play(&mut panel, &mut t);
    for at in &args[4.min(args.len())..] {
        let (x, y) = at.split_once(',').unwrap();
        eprintln!("{at}: {:?}", panel.click((x.parse().unwrap(), y.parse().unwrap()), t));
        t += 900.0;
    }
    play(&mut panel, &mut t);
    let scale = args.get(3).map_or(2.0, |s| s.parse().unwrap());
    let started = std::time::Instant::now();
    let png = panel.png(scale, t).unwrap();
    eprintln!("drawn and encoded in {:?}", started.elapsed());
    std::fs::write(&args[2], png).unwrap();
}
