//! `picture <package folder> <out.png> [scale] [click x,y]…`
//! (`PLACE=tablet` or `strip`: the drawing for that place. `LESS=1`: as someone
//! sees it who asked for less motion. `LOUD=-30`: a sound that loud, in dB.
//! `ON="In|Kick"`: an equaliser on a track in a folder, `WORDS="name_3=Beater"`
//! what its block keeps in words, `HIDDEN=1` without its regions.)
use effect_panel::PanelSurface;
use std::sync::Arc;
fn main() {
    let args: Vec<String> = std::env::args().collect();
    let read = face_library::read_package(args[1].as_ref(), face_library::Origin::Factory, &effect_schemas::all());
    let place = std::env::var("PLACE").ok().map(|p| match p.as_str() {
        "tablet" => effect_face::Place::Tablet,
        "strip" => effect_face::Place::Strip,
        "phone" => effect_face::Place::Phone,
        _ => panic!("PLACE is tablet, strip or phone"),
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
    // The files it holds: `ASSET=<path>`, `STATE=<json>`.
    panel.show_files(&effect_face::Files {
        asset: std::env::var("ASSET").ok(),
        state: std::env::var("STATE").ok(),
    });
    if let Ok(text) = std::env::var("HOST") {
        let (track, preset) = text.split_once('|').unwrap();
        panel.show_host(Some(&effect_panel::HostBar {
            track: track.into(),
            preset: preset.into(),
            has_before: false,
            has_after: true,
            on_b: false,
            missing: std::env::var_os("MISSING").is_some(),
        }));
    }
    if let Ok(track) = std::env::var("ON") {
        let words = std::env::var("WORDS").unwrap_or_default();
        let words = words.split('|').filter_map(|word| word.split_once('='));
        panel.show_names(effect_panel::Names {
            words: words.map(|(key, text)| (key.into(), text.into())).collect(),
            tracks: track.split('|').map(str::to_owned).collect(),
            profiles: Arc::new(effect_panel::names::profiles()),
            shown: std::env::var_os("HIDDEN").is_none(),
        });
    }
    panel.show_less_motion(std::env::var_os("LESS").is_some());
    let loud: f64 = std::env::var("LOUD").map_or(-10.0, |db| db.parse().unwrap());
    // A chord's harmonics over a falling floor, as fine as the EQ's feed,
    // `by` semitones higher.
    let shifted = |lift: f64, by: f64| {
        (0..480)
            .map(|i| {
                let hz = 20.0 * 1000f64.powf(i as f64 / 479.0) * (-by / 12.0).exp2();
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
    let spectrum = |lift: f64| shifted(lift, 0.0);
    // A groove, as the compressor traces it: a hit every half beat over a
    // sung line, 6 dB taken from what is over the threshold. What another
    // effect does to its own sound, by the folder its package is in.
    let effect = std::path::Path::new(&args[1])
        .parent()
        .and_then(|p| p.file_name())
        .unwrap_or_default();
    let kept = |id: &str, default: f64| held.get(id).copied().unwrap_or(default);
    let point = |i: usize| {
        let s = i as f64 * 7.2 / 480.0;
        let hit = |every: f64, off: f64, peak: f64, fall: f64| peak - (s + every - off).rem_euclid(every) * fall;
        let sung = -24.0 + 5.0 * (s * 2.1).sin() + 2.0 * (s * 31.0).sin() * (s * 7.0).cos();
        let hits = hit(0.5, 0.0, -5.0, 90.0).max(hit(1.0, 0.25, -9.0, 60.0));
        match effect.to_str() {
            // A tom with the kit in its microphone: shut between its hits.
            Some("gate") => {
                let tom = hit(1.0, 0.1, -4.0, 55.0).max(hit(2.0, 1.55, -9.0, 60.0));
                let since = (s + 0.9).rem_euclid(1.0).min((s + 0.45).rem_euclid(2.0));
                let shut = -((since - 0.24).max(0.0) * 260.0).min(kept("range", 90.0).min(-kept("reduction", -90.0)));
                (tom.max(sung - 9.0), shut)
            }
            Some("limiter" | "master-limiter") => {
                let level = hits.max(-7.0 + 2.4 * (s * 7.0).sin() + 1.6 * (s * 31.0).sin()) + kept("in_gain", 0.0);
                (level, -(level - kept("ceiling", -0.3)).max(0.0))
            }
            // Hits, each more at its front and less after it.
            Some("transient") => {
                let since = s.rem_euclid(0.5).min((s - 0.25).rem_euclid(1.0));
                let front = kept("attack", 0.0) * (-since / 0.02).exp();
                let rest = kept("sustain", 0.0) * (1.0 - (-since / 0.05).exp()) * (-since / 0.4).exp();
                (hits.max(sung - 14.0), front + rest)
            }
            // What it listens for: four esses a phrase over a quiet rest.
            Some("de-esser") => {
                let ess = [(0.42, 0.17, 1.0), (1.02, 0.1, 0.72), (1.55, 0.22, 0.95), (2.2, 0.08, 0.6)];
                // It ends in the middle of one.
                let phrase = (s + 2.115).rem_euclid(2.6);
                let loud = ess
                    .iter()
                    .map(|(at, w, g)| g * (-2.2 * ((phrase - at) / w).powi(2)).exp())
                    .fold(0.0, f64::max);
                let level = -52.0 + 40.0 * loud + 3.0 * (s * 40.0).sin();
                (level, -((level - kept("threshold", -30.0)) * 0.9).clamp(0.0, kept("range", 6.0)))
            }
            _ => {
                let level = hits.max(sung);
                (level, -(level + 24.0).max(0.0) * 0.55)
            }
        }
    };
    // What one that changes a sound's colour or pitch makes of the chord, and
    // the harmonics of a low bass note.
    let made: Vec<f64> = match effect.to_str() {
        Some("pitch") => shifted(-3.0, kept("semitones", 0.0) + kept("cents", 0.0) / 100.0),
        Some("unison") => {
            let sides = [-0.3, 0.3].map(|by| shifted(2.0, by * kept("detune", 12.0) / 12.0));
            sides[0].iter().zip(&sides[1]).map(|(a, b)| a.max(*b)).collect()
        }
        Some("amp-sim" | "nam") => spectrum(16.0)
            .iter()
            .enumerate()
            .map(|(i, db)| {
                let hz = 20.0 * 1000f64.powf(i as f64 / 479.0);
                db + 5.0 - 10.0 * (1.0 + (hz / 5200.0).powi(8)).log10() - 10.0 * (1.0 + (75.0 / hz).powi(4)).log10()
            })
            .collect(),
        _ => spectrum(6.0),
    };
    let low = |harmonics: std::ops::Range<i32>, by: f64| {
        (0..480)
            .map(|i| {
                let hz = 20.0 * 1000f64.powf(f64::from(i) / 479.0);
                let of = |h: i32| by - 7.0 * f64::from(h).log2() - ((hz / (55.0 * f64::from(h))).log2() * 16.0).powi(2);
                harmonics.clone().map(of).fold(-78.0 + 3.0 * (f64::from(i) * 0.7).sin(), f64::max)
            })
            .collect::<Vec<f64>>()
    };
    let bass = effect == "bass-enhancer";
    // A sung line that comes in under its notes, and is brought to them.
    let sung = |i: usize| {
        let s = i as f64 / 240.0 * 5.0;
        let into = (s + 0.4).rem_euclid(1.3);
        -46.0 * (-into / 0.16).exp() + 17.0 * (s * 33.0).sin() * (into - 0.35).clamp(0.0, 0.6) - 9.0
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
            panel.feed("spectrum", &made, now);
            panel.feed("spectrum_input", &if bass { low(1..4, -12.0) } else { spectrum(0.0) }, now);
            if bass {
                panel.feed("spectrum_wet", &low(2..9, -14.0), now);
            }
            if effect == "cab" {
                // A twelve-inch speaker: a low bump, a rise at 3 kHz, then down.
                let response = |i: u32| {
                    let hz = 20.0 * 1000f64.powf((f64::from(i) + 0.5) / 128.0);
                    let hump = |at: f64, wide: f64, high: f64| high * (-((hz / at).log2() / wide).powi(2)).exp();
                    let low = -10.0 * (1.0 + (78.0 / hz).powi(4)).log10();
                    let high = -10.0 * (1.0 + (hz / 4300.0).powi(6)).log10();
                    let rough = (f64::from(i) * 0.9).sin() * 0.7 + (f64::from(i) * 2.3).sin() * 0.5;
                    low + high + hump(120.0, 0.6, 5.0) + hump(2900.0, 0.55, 7.0) - hump(480.0, 0.8, 4.0) + rough - 7.0
                };
                panel.feed("spectrum_response", &(0..128).map(response).collect::<Vec<_>>(), now);
            }
            if effect == "pitch-correction" {
                let line: Vec<f64> = (0..240).map(sung).collect();
                let played: Vec<f64> = line.iter().map(|cents| cents * 0.16).collect();
                panel.feed("pitch_sung", &line, now);
                panel.feed("pitch_played", &played, now);
                panel.feed("note_aimed", &[57.0], now);
                panel.feed("pitch_pull", &[-line[239].round()], now);
                for (key, lit) in [0.4, 0.0, 0.4, 0.0, 0.4, 0.4, 0.0, 0.4, 0.0, 1.0, 0.0, 0.4].iter().enumerate() {
                    panel.feed(&format!("pitch_key_{key}"), &[*lit], now);
                }
            }
            panel.feed("output", &[-12.0, -13.5], now);
            panel.feed("input_trace", &of(|p| p.0), now);
            panel.feed("output_trace", &of(|p| p.0 + p.1), now);
            panel.feed("gain_reduction_trace", &of(|p| p.1), now);
            panel.feed("beat_trace", &beats, now);
            panel.feed("input", &[loud], now);
            if effect == "drum-trigger" {
                // A hit every 32 points, each its own level.
                let (mut levels, mut velocities) = (vec![-96.0; 480], vec![0.0; 480]);
                for (hit, i) in (4..480).step_by(32).enumerate() {
                    levels[i] = [-6.0, -17.0, -9.0, -21.0, -5.0, -14.0][hit % 6];
                    velocities[i] = [118.0, 88.0, 109.0, 79.0, 121.0, 95.0][hit % 6];
                }
                let heard: Vec<f64> = (0..480_usize)
                    .map(|i| {
                        let since = (i + 32 - 4) % 32;
                        let level = levels[(i + 480 - since) % 480];
                        (level - since as f64 * 1.9).max(-52.0 + 3.0 * (i as f64 * 0.8).sin())
                    })
                    .collect();
                panel.feed("input_trace", &heard, now);
                panel.feed("hit_levels", &levels, now);
                panel.feed("hit_velocities", &velocities, now);
            }
            if let Some(repeats) = &repeats {
                panel.feed("repeats", repeats, now);
                panel.feed("loop_left", &looped, now);
                panel.feed("loop_right", &looped, now);
                panel.feed("wet", &[-15.0, -17.0], now);
                panel.feed("spectrum_wet", &spectrum(-4.0), now);
            }
            let last = point(479);
            let reduced = if effect == "comp" { -4.7 } else { last.1 };
            panel.feed("gain_reduction", &[reduced], now);
            panel.feed("sidechain", &[last.0], now);
            panel.feed("output_true_peak", &[last.0 + last.1, last.0 + last.1 - 0.8], now);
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
                panel.feed(&format!("band_input_{n}"), &[loud - 1.0 - 3.0 * f64::from(n)], now);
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
