//! Tries the library on a recorded song: `song <project.RPP>`.
//!
//! Reads the lanes that play of a few of its tracks (it writes nothing), finds
//! the onsets, and prints how tight each part is before and after: once by the
//! plan's own references, and once by finding the onsets again in the sliced
//! part and measuring each to the nearest of the reference's, which knows
//! nothing of the plan.

use std::path::Path;
use std::time::Instant;

use hits_dsp::{Gate, attack_peak, attack_start, gate};
use part_tightening_dsp::{Move, Note, Settings, against_hits, against_lead, markers, pieces, tightness};

const RATE: f64 = 48_000.0;

/// What a track plays, from the start of the song. `nth` of the tracks of that name.
fn track(project: &Path, text: &str, name: &str, nth: usize) -> Vec<f32> {
    let track = text
        .split("\n  <TRACK")
        .skip(1)
        .filter(|t| {
            t.lines()
                .find_map(|l| l.trim().strip_prefix("NAME "))
                .is_some_and(|n| n.trim().trim_matches('"') == name)
        })
        .nth(nth)
        .unwrap_or_else(|| panic!("no track {name} {nth}"));
    let number = |item: &str, key: &str, at: usize| -> Option<f64> {
        let line = item.lines().find_map(|l| l.trim().strip_prefix(key)?.strip_prefix(' '))?;
        line.split(' ').nth(at)?.parse().ok()
    };
    let playing = number(track, "LANESOLO", 0).map_or(1, |m| m as u32);
    let mut out = Vec::new();
    for item in track.split("\n    <ITEM").skip(1) {
        let lane = number(item, "YPOS", 0).unwrap_or(0.0) / number(item, "YPOS", 1).unwrap_or(1.0);
        if playing >> (lane.round() as u32) & 1 == 0 || number(item, "MUTE", 0) == Some(1.0) {
            continue;
        }
        let Some(file) = item.lines().find_map(|l| l.trim().strip_prefix("FILE ")) else {
            continue;
        };
        let file = project.with_file_name("").join(file.split('"').nth(1).unwrap_or(file));
        let samples = |key| (number(item, key, 0).unwrap_or(0.0) * RATE).round() as usize;
        let (position, length, offset) = (samples("POSITION"), samples("LENGTH"), samples("SOFFS"));
        let mut wav = hound::WavReader::open(&file).unwrap_or_else(|e| panic!("{}: {e}", file.display()));
        let spec = wav.spec();
        assert_eq!((spec.sample_rate, spec.channels), (RATE as u32, 1), "{}", file.display());
        wav.seek(offset as u32).expect("the item starts in its file");
        let full = 2.0_f32.powi(i32::from(spec.bits_per_sample) - 1);
        let audio: Vec<f32> = match spec.sample_format {
            hound::SampleFormat::Float => wav.samples::<f32>().take(length).map_while(Result::ok).collect(),
            hound::SampleFormat::Int => wav
                .samples::<i32>()
                .take(length)
                .map_while(Result::ok)
                .map(|s| s as f32 / full)
                .collect(),
        };
        if out.len() < position + audio.len() {
            out.resize(position + audio.len(), 0.0);
        }
        out[position..position + audio.len()].copy_from_slice(&audio);
    }
    out
}

/// The onsets of a track: a gate `under` dB below its loudest.
fn onsets(audio: &[f32], under: f64, retrig_secs: f64) -> Vec<Note> {
    let loudest = f64::from(audio.iter().fold(0.0_f32, |m, s| m.max(s.abs())));
    let set = Gate {
        threshold_db: 20.0 * loudest.max(1e-9).log10() - under,
        crest_db: 5.0,
        retrig_secs,
    };
    gate(audio, RATE, &set)
        .into_iter()
        .map(|at| {
            let start = attack_start(audio, RATE, at);
            Note {
                at: start as f64 / RATE,
                strength: (f64::from(attack_peak(audio, RATE, start)) / loudest).sqrt().min(1.0),
            }
        })
        .collect()
}

/// The part as its slices play it.
fn render(audio: &[f32], moves: &[Move], settings: &Settings) -> Vec<f32> {
    let end = audio.len() as f64 / RATE;
    // The quietest 1 ms.
    let quiet = |from: f64, to: f64| {
        let first = (from * RATE) as usize;
        let part = &audio[first.min(audio.len())..((to * RATE) as usize).min(audio.len())];
        let level = |w: &[f32]| w.iter().map(|s| s * s).sum::<f32>();
        let best = part.chunks(48).enumerate().min_by(|a, b| level(a.1).total_cmp(&level(b.1)));
        from + best.map_or(0.0, |(i, _)| i as f64 * 0.001)
    };
    let plan = pieces(moves, (0.0, end), &quiet, settings);
    let mut out = vec![0.0; audio.len()];
    for p in &plan {
        let (source, place) = ((p.from.0 * RATE).round() as usize, (p.to.0 * RATE).round() as i64);
        let count = ((p.from.1 - p.from.0) * RATE).round() as usize;
        for i in 0..count {
            let t = i as f64 / RATE;
            let gain = (t / p.fade_in.max(1e-9))
                .min((p.from.1 - p.from.0 - t) / p.fade_out.max(1e-9))
                .clamp(0.0, 1.0);
            let at = usize::try_from(place + i as i64).ok().and_then(|at| out.get_mut(at));
            if let (Some(out), Some(s)) = (at, audio.get(source + i)) {
                *out += s * gain as f32;
            }
        }
    }
    println!("  {} slices, {} markers", plan.len(), markers(moves, (0.0, end), settings).len());
    out
}

/// Each onset's distance to the nearest of `reference`, for those within 80 ms:
/// how many, the average, the median and the nine-in-ten, ms.
fn measured(part: &[Note], reference: &[Note]) -> String {
    let mut far: Vec<f64> = part
        .iter()
        .filter_map(|n| reference.iter().map(|r| (r.at - n.at).abs()).min_by(f64::total_cmp))
        .filter(|&d| d <= 0.08)
        .map(|d| 1e3 * d)
        .collect();
    far.sort_by(f64::total_cmp);
    let at = |q: f64| far.get((far.len() as f64 * q) as usize).copied().unwrap_or(0.0);
    let mean = far.iter().sum::<f64>() / far.len().max(1) as f64;
    format!(
        "{} onsets, average {mean:.1}, median {:.1}, 90% under {:.1} ms",
        far.len(),
        at(0.5),
        at(0.9)
    )
}

fn report(name: &str, audio: &[f32], moves: &[Move], reference: &[Note], detect: (f64, f64), started: Instant) {
    println!("{name} ({:.1} s to plan)", started.elapsed().as_secs_f64());
    let t = tightness(moves);
    let followed = moves.iter().filter(|m| m.against.is_some()).count();
    println!(
        "  plan: {} notes, {followed} follow, {} moved, {:.1} -> {:.1} ms, worst {:.1}, {} unsure",
        t.notes,
        t.moved,
        t.before_ms,
        t.after_ms,
        t.worst_ms,
        t.unsure.len()
    );
    let after = render(audio, moves, &Settings::default());
    println!("  heard before: {}", measured(&onsets(audio, detect.0, detect.1), reference));
    println!("  heard after:  {}", measured(&onsets(&after, detect.0, detect.1), reference));
}

fn main() {
    let project = std::env::args().nth(1).expect("song <project.RPP>");
    let project = Path::new(&project);
    let text = String::from_utf8_lossy(&std::fs::read(project).expect("the project")).into_owned();
    let settings = Settings::default();
    let load = |name, nth| track(project, &text, name, nth);

    let (voice, double) = (load("Lead Vocal", 0), load("Lead Vocal DBL", 0));
    let sung = (30.0, 0.12);
    let started = Instant::now();
    let moves = against_lead(&double, &voice, RATE, &onsets(&double, sung.0, sung.1), &settings);
    report(
        "Double against lead vocal",
        &double,
        &moves,
        &onsets(&voice, sung.0, sung.1),
        sung,
        started,
    );

    let struck = (30.0, 0.05);
    let mut drums = onsets(&load("In", 0), 26.0, 0.05);
    drums.extend(onsets(&load("Top", 0), 14.0, 0.05));
    drums.sort_by(|a, b| a.at.total_cmp(&b.at));
    let bass = load("Crunch", 0);
    let started = Instant::now();
    let notes = onsets(&bass, struck.0, struck.1);
    let moves = against_hits(&notes, &drums, None, &settings);
    report("Bass against kick and snare", &bass, &moves, &drums, struck, started);
    let sixteenth = 60.0 / 170.0 / 4.0;
    let grid: Vec<f64> = (0..(bass.len() as f64 / RATE / sixteenth) as usize)
        .map(|i| i as f64 * sixteenth)
        .collect();
    let started = Instant::now();
    let moves = against_hits(&notes, &drums, Some(&grid), &settings);
    report("Bass against kick, snare and sixteenths", &bass, &moves, &drums, struck, started);

    let (left, right) = (load("DI", 0), load("DI", 1));
    let started = Instant::now();
    let moves = against_lead(&right, &left, RATE, &onsets(&right, struck.0, struck.1), &settings);
    report(
        "Right guitar against left (DI)",
        &right,
        &moves,
        &onsets(&left, struck.0, struck.1),
        struck,
        started,
    );
}
