//! How well a voice is heard, against pitch and notes that are known.
//!
//! `cargo run --release -p vocal-tuning-dsp --example listening -- <folder>`
//!
//! The folder holds `x.wav` with `x.csv` or `x_f0.csv` beside it (a line a
//! moment: seconds, Hz, 0 unsung), and maybe `x_notesA1.csv` (seconds, Hz,
//! seconds long). Made for MDB-stem-synth (its pitch is exact: the stems are
//! resynthesised from it) and vocadito (marked by hand).

use std::path::{Path, PathBuf};

use pitch_detection_dsp::{AnalyzeConfig, analyze};
use vocal_tuning_dsp::{CURVE_HOP, Heard, to_midi};

#[derive(Default, Clone)]
struct Score {
    voiced: f64,
    heard: f64,
    near: f64,
    octave: f64,
    other: f64,
    unvoiced: f64,
    false_alarm: f64,
    cents: Vec<f64>,
}

impl Score {
    fn add(&mut self, truth: f64, heard: Option<f64>) {
        if truth <= 0.0 {
            self.unvoiced += 1.0;
            self.false_alarm += f64::from(heard.is_some());
            return;
        }
        self.voiced += 1.0;
        let Some(heard) = heard else { return };
        self.heard += 1.0;
        let off = (heard - to_midi(truth)) * 100.0;
        if off.abs() <= 50.0 {
            self.near += 1.0;
            self.cents.push(off.abs());
        } else if (off.abs() / 1200.0).round() >= 1.0 && (off.abs() - (off.abs() / 1200.0).round() * 1200.0).abs() < 50.0 {
            self.octave += 1.0;
        } else {
            self.other += 1.0;
        }
    }

    fn join(&mut self, other: &Score) {
        self.voiced += other.voiced;
        self.heard += other.heard;
        self.near += other.near;
        self.octave += other.octave;
        self.other += other.other;
        self.unvoiced += other.unvoiced;
        self.false_alarm += other.false_alarm;
        self.cents.extend(&other.cents);
    }

    fn line(&mut self, name: &str) -> String {
        self.cents.sort_by(f64::total_cmp);
        let at = |part: f64| {
            self.cents
                .get((self.cents.len() as f64 * part) as usize)
                .copied()
                .unwrap_or(f64::NAN)
        };
        let of = |x: f64, y: f64| 100.0 * x / y.max(1.0);
        format!(
            "| {name} | {:.1} | {:.1} | {:.2} | {:.2} | {:.1} | {:.1} | {:.1} |",
            of(self.heard, self.voiced),
            of(self.near, self.heard),
            of(self.octave, self.heard),
            of(self.other, self.heard),
            of(self.false_alarm, self.unvoiced),
            at(0.5),
            at(0.95),
        )
    }
}

/// Notes found, notes there, and those that agree: within 50 ms, and 50
/// cents of the pitch.
#[derive(Default, Clone, Copy)]
struct Notes {
    found: f64,
    there: f64,
    onset: f64,
    pitch: f64,
}

fn compare(found: &[(f64, f64)], there: &[(f64, f64)]) -> Notes {
    let match_up = |cents: f64| {
        let mut used = vec![false; found.len()];
        there
            .iter()
            .filter(|(start, pitch)| {
                let best = found
                    .iter()
                    .enumerate()
                    .filter(|(n, note)| !used[*n] && (note.0 - start).abs() <= 0.05 && ((note.1 - pitch) * 100.0).abs() <= cents)
                    .min_by(|a, b| (a.1.0 - start).abs().total_cmp(&(b.1.0 - start).abs()));
                best.map(|(n, _)| used[n] = true).is_some()
            })
            .count() as f64
    };
    Notes {
        found: found.len() as f64,
        there: there.len() as f64,
        onset: match_up(f64::MAX),
        pitch: match_up(50.0),
    }
}

fn numbers(path: &Path) -> Vec<Vec<f64>> {
    let text = std::fs::read_to_string(path).unwrap_or_default();
    text.lines()
        .map(|line| line.split(',').filter_map(|x| x.trim().parse().ok()).collect())
        .collect()
}

fn mono(path: &Path) -> (Vec<f32>, f64) {
    let mut reader = hound::WavReader::open(path).expect("a WAV file");
    let spec = reader.spec();
    let samples: Vec<f32> = match spec.sample_format {
        hound::SampleFormat::Float => reader.samples::<f32>().map(Result::unwrap).collect(),
        hound::SampleFormat::Int => reader
            .samples::<i32>()
            .map(|x| x.unwrap() as f32 / (1i64 << (spec.bits_per_sample - 1)) as f32)
            .collect(),
    };
    let channels = usize::from(spec.channels);
    (
        samples
            .chunks(channels)
            .map(|frame| frame.iter().sum::<f32>() / channels as f32)
            .collect(),
        f64::from(spec.sample_rate),
    )
}

struct Answer {
    scores: [Score; 3],
    notes: [Notes; 2],
    seconds: f64,
    took: f64,
}

fn hear(wav: &Path) -> Answer {
    let (samples, rate) = mono(wav);
    let stem = wav.with_extension("");
    let beside = |end: &str| PathBuf::from(format!("{}{end}", stem.display()));
    let truth = numbers(&if beside("_f0.csv").exists() {
        beside("_f0.csv")
    } else {
        beside(".csv")
    });
    let clock = std::time::Instant::now();
    let heard = Heard::listen(&samples, rate);
    let ours = heard.notes();
    let took = clock.elapsed().as_secs_f64();
    let frames = pitch_detection_dsp::SwiftF0::new().track(&samples, rate);
    let wide: Vec<f64> = samples.iter().map(|x| f64::from(*x)).collect();
    let yin = analyze(&wide, rate, AnalyzeConfig::default());
    let hop = yin.hop as f64 / rate;
    // YIN's frame starts at its time; its middle is half a window later.
    let late = 2.0 * hop;
    let mut scores = [Score::default(), Score::default(), Score::default()];
    for moment in truth.iter().filter(|line| line.len() >= 2) {
        let (at, hz) = (moment[0], moment[1]);
        let by_yin = yin
            .frames
            .get(((at - late) / hop).round().max(0.0) as usize)
            .and_then(|frame| frame.f0_hz)
            .map(to_midi);
        let raw = frames
            .get((at / 0.016).round() as usize)
            .and_then(|frame| frame.voiced())
            .map(|hz| to_midi(f64::from(hz)));
        let point = heard
            .curve
            .get((at / CURVE_HOP).round() as usize)
            .copied()
            .filter(|pitch| !pitch.is_nan());
        for (score, answer) in scores.iter_mut().zip([by_yin, raw, point.map(f64::from)]) {
            score.add(hz, answer);
        }
    }
    let there: Vec<(f64, f64)> = numbers(&beside("_notesA1.csv"))
        .iter()
        .filter(|line| line.len() >= 3)
        .map(|line| (line[0], to_midi(line[1])))
        .collect();
    let by_yin: Vec<(f64, f64)> = yin
        .notes
        .iter()
        .map(|note| (note.start_frame as f64 * hop + late, note.median_midi))
        .collect();
    let ours: Vec<(f64, f64)> = ours.iter().map(|note| (note.start, note.sung)).collect();
    let notes = if there.is_empty() {
        [Notes::default(); 2]
    } else {
        [compare(&by_yin, &there), compare(&ours, &there)]
    };
    Answer {
        scores,
        notes,
        seconds: samples.len() as f64 / rate,
        took,
    }
}

fn main() {
    let folder = std::env::args().nth(1).expect("the folder of takes");
    let mut takes: Vec<PathBuf> = std::fs::read_dir(folder)
        .expect("a folder")
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|end| end == "wav"))
        .collect();
    takes.sort();
    let workers = 12;
    let answers: Vec<Answer> = std::thread::scope(|scope| {
        let threads: Vec<_> = (0..workers)
            .map(|worker| {
                let takes = &takes;
                scope.spawn(move || {
                    takes
                        .iter()
                        .skip(worker)
                        .step_by(workers)
                        .map(|take| hear(take))
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        threads.into_iter().flat_map(|thread| thread.join().unwrap()).collect()
    });
    println!(
        "| detector | voiced heard % | within 50c % | octave off % | other off % | false alarm % | median c | 95th c |\n|---|---|---|---|---|---|---|---|"
    );
    for (n, name) in ["YIN (the crate's old way)", "SwiftF0 frames", "SwiftF0 + marks"]
        .iter()
        .enumerate()
    {
        let mut all = Score::default();
        answers.iter().for_each(|answer| all.join(&answer.scores[n]));
        println!("{}", all.line(name));
    }
    for (n, name) in ["old segmenter on YIN", "ours"].iter().enumerate() {
        let sum = |of: fn(&Notes) -> f64| answers.iter().map(|answer| of(&answer.notes[n])).sum::<f64>();
        let (found, there) = (sum(|n| n.found), sum(|n| n.there));
        if there > 0.0 {
            println!(
                "notes, {name}: {found} found, {there} there; F1 by onset {:.3}, by onset and pitch {:.3}",
                2.0 * sum(|n| n.onset) / (found + there),
                2.0 * sum(|n| n.pitch) / (found + there)
            );
        }
    }
    let (seconds, took) = answers.iter().fold((0.0, 0.0), |(s, t), a| (s + a.seconds, t + a.took));
    println!(
        "{} takes, {seconds:.0} s; listening took {took:.1} s of one core ({:.0} times real time)",
        answers.len(),
        seconds / took
    );
}
