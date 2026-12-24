//! Live pitch correction, measured: on a made-up voice whose pitch is known,
//! and on a recording.
//!
//! `measure` prints the table of the feature's README. `measure IN.wav
//! OUT.wav KEY SCALE SPEED_MS VIBRATO [live]` corrects a recording (a key's
//! and a scale's place, as the parameters have them) and says how far from
//! the key's notes it is sung before and after. The pitch is heard by the
//! note editor's detector, which shares nothing with the corrector's.

use std::time::Instant;

use pitch_correction_dsp::{Aim, Corrector, Settings};
use vocal_tuning_dsp::{Heard, to_hz};
use voice::{Part, RATE, Sung, hold, sing};

#[path = "../../vocal-tuning-dsp/src/tests/voice.rs"]
mod voice;

type Failed = Box<dyn std::error::Error>;

fn settings(speed: f64, vibrato: f64, notes: [bool; 12]) -> Settings {
    Settings {
        aim: Aim {
            notes,
            speed,
            humanise: 0.0,
            vibrato,
            amount: 1.0,
            reference: 440.0,
        },
        formant: 0.0,
        lowest: 100.0,
        low_latency: false,
    }
}

/// What comes out, its delay taken off, and the part of real time it took.
fn corrected(settings: Settings, samples: &[f32], rate: f64) -> (Vec<f32>, f64, u32) {
    let mut corrector = Corrector::new(rate, settings);
    let late = corrector.latency();
    let started = Instant::now();
    let mut out: Vec<f32> = samples
        .iter()
        .chain(std::iter::repeat_n(&0.0, late as usize))
        .map(|&x| corrector.process([x, x])[0])
        .collect();
    let spent = started.elapsed().as_secs_f64() / (samples.len() as f64 / rate);
    out.drain(..late as usize);
    (out, spent, late)
}

/// The median and the 95th percentile.
fn spread(mut off: Vec<f64>) -> (f64, f64) {
    off.sort_by(f64::total_cmp);
    let at = |part: f64| off.get(((off.len() as f64 - 1.0) * part) as usize).copied().unwrap_or(f64::NAN);
    (at(0.5), at(0.95))
}

/// The sharpest corner in a stretch: a click is one the voice hasn't.
fn corner(samples: &[f32], around: usize, reach: usize) -> f32 {
    let (from, to) = (around.saturating_sub(reach), (around + reach).min(samples.len()));
    samples[from..to]
        .windows(3)
        .map(|w| (w[0] - 2.0 * w[1] + w[2]).abs())
        .fold(0.0, f32::max)
}

fn made_up() {
    println!("| voice | mode | delay | off before | off after, median and 95th | of a core |\n|---|---|---|---|---|---|");
    for (name, note, lowest) in [
        ("low male, 98 Hz", 43.0, 65.0),
        ("tenor, 220 Hz", 57.0, 100.0),
        ("alto, 440 Hz", 69.0, 100.0),
        ("soprano, 880 Hz", 81.0, 170.0),
    ] {
        for live in [false, true] {
            let Sung { samples, .. } = sing(&[Part::Rest { seconds: 0.2 }, hold(note - 0.35, 2.0), Part::Rest { seconds: 0.2 }]);
            let settings = Settings {
                lowest,
                low_latency: live,
                ..settings(0.0, 0.0, [true; 12])
            };
            let (out, spent, late) = corrected(settings, &samples, RATE);
            let heard = Heard::listen(&out, RATE);
            let (median, most) = spread(
                steps(0.4, 2.0)
                    .filter_map(|t| heard.pitch_at(t))
                    .map(|p| (p - note).abs() * 100.0)
                    .collect(),
            );
            let mode = if live { "Live" } else { "Playback" };
            println!(
                "| {name} | {mode} | {:.1} ms | 35 cents | {median:.1}, {most:.1} cents | {:.1} % |",
                f64::from(late) / RATE * 1000.0,
                spent * 100.0
            );
        }
    }
    println!("\n| a melody's note changes | the sharpest corner within 40 ms, against the voice's own there |\n|---|---|");
    let sung = sing(&[
        Part::Rest { seconds: 0.2 },
        hold(60.3, 0.4),
        Part::Glide { to: 63.8, seconds: 0.06 },
        hold(63.8, 0.4),
        Part::Glide { to: 67.3, seconds: 0.03 },
        hold(67.3, 0.4),
        Part::Glide { to: 59.7, seconds: 0.08 },
        hold(59.7, 0.4),
        Part::Rest { seconds: 0.2 },
    ]);
    for (speed, live) in [(0.0, false), (0.025, false), (0.0, true)] {
        let (out, ..) = corrected(
            Settings {
                low_latency: live,
                ..settings(speed, 0.0, [true; 12])
            },
            &sung.samples,
            RATE,
        );
        let ratios: Vec<String> = [0.63, 1.075, 1.53]
            .iter()
            .map(|t| (t * RATE) as usize)
            .map(|at| {
                format!(
                    "{:+.1} dB",
                    20.0 * (corner(&out, at, 1920) / corner(&sung.samples, at, 1920)).log10()
                )
            })
            .collect();
        println!(
            "| {} ms{} | {} |",
            speed * 1000.0,
            if live { ", Live" } else { "" },
            ratios.join(", ")
        );
    }
}

fn steps(from: f64, to: f64) -> impl Iterator<Item = f64> {
    (0..((to - from) / 0.01) as usize).map(move |n| from + n as f64 * 0.01)
}

fn recording(args: &[String]) -> Result<(), Failed> {
    let [input, output, key, scale, speed, vibrato, rest @ ..] = args else {
        return Err("IN OUT KEY SCALE SPEED VIBRATO [live]".into());
    };
    let mut reader = hound::WavReader::open(input)?;
    let spec = reader.spec();
    let all: Vec<f32> = match spec.sample_format {
        hound::SampleFormat::Float => reader.samples::<f32>().collect::<Result<_, _>>()?,
        hound::SampleFormat::Int => {
            let full = 2f32.powi(i32::from(spec.bits_per_sample) - 1);
            reader
                .samples::<i32>()
                .map(|x| x.map(|x| x as f32 / full))
                .collect::<Result<_, _>>()?
        }
    };
    let samples: Vec<f32> = all
        .chunks(usize::from(spec.channels))
        .map(|frame| frame.iter().sum::<f32>() / frame.len() as f32)
        .collect();
    let rate = f64::from(spec.sample_rate);
    let notes = pitch_correction::Notes::of_key(key.parse()?, scale.parse()?).each();
    let live = rest.first().is_some_and(|word| word == "live");
    let settings = Settings {
        low_latency: live,
        ..settings(speed.parse::<f64>()? / 1000.0, vibrato.parse()?, notes)
    };
    let (out, spent, late) = corrected(settings, &samples, rate);
    let off = |samples: &[f32]| {
        let heard = Heard::listen(samples, rate);
        let away = |pitch: f64| {
            (-12..12)
                .map(|by| pitch.round() + f64::from(by))
                .filter(|note| notes[note.rem_euclid(12.0) as usize])
                .map(|note| (pitch - note).abs() * 100.0)
                .fold(f64::MAX, f64::min)
        };
        let pitches: Vec<Option<f64>> = steps(0.0, samples.len() as f64 / rate).map(|t| heard.pitch_at(t)).collect();
        let slips = pitches
            .windows(2)
            .filter(|pair| matches!(pair, [Some(a), Some(b)] if (a - b).abs() > 9.0))
            .count();
        // Held: the pitch 60 ms either side is near.
        let held = pitches
            .windows(13)
            .filter_map(|w| Some((w[0]?, w[6]?, w[12]?)))
            .filter(|(a, b, c)| (a - b).abs().max((c - b).abs()) < 0.5)
            .map(|(_, b, _)| away(b));
        (spread(held.collect()), slips)
    };
    let (((before, before_most), slips), ((after, after_most), slips_after)) = (off(&samples), off(&out));
    println!(
        "{:.1} s, {:.1} ms late, {:.1} % of a core; held moments off the key: median {before:.1} -> {after:.1}, 95th {before_most:.1} -> {after_most:.1} cents; octave jumps {slips} -> {slips_after}",
        samples.len() as f64 / rate,
        f64::from(late) / rate * 1000.0,
        spent * 100.0,
    );
    let mut writer = hound::WavWriter::create(
        output,
        hound::WavSpec {
            channels: 1,
            bits_per_sample: 32,
            sample_format: hound::SampleFormat::Float,
            ..spec
        },
    )?;
    out.iter().try_for_each(|&x| writer.write_sample(x))?;
    writer.finalize()?;
    Ok(())
}

fn main() -> Result<(), Failed> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() {
        made_up();
        return Ok(());
    }
    recording(&args)
}
