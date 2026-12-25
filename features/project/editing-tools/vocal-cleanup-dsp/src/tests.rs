use crate::{Found, Kind, Settings, attacks, between_phrases, played, sounding, zero_near};

const RATE: f64 = 48_000.0;

/// White noise, the same every time.
struct Dice(u32);

impl Dice {
    fn next(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        f64::from(self.0) / f64::from(u32::MAX) * 2.0 - 1.0
    }
}

fn gain(db: f64) -> f64 {
    10_f64.powf(db / 20.0)
}

/// A take with a quiet room under it.
struct Take {
    samples: Vec<f32>,
    dice: Dice,
}

impl Take {
    fn new(seconds: f64) -> Self {
        let mut dice = Dice(7);
        let samples = (0..(seconds * RATE) as usize).map(|_| (dice.next() * gain(-80.0)) as f32).collect();
        Self { samples, dice }
    }

    fn add(&mut self, from: f64, to: f64, mut wave: impl FnMut(f64, &mut Dice) -> f64) {
        for i in (from * RATE) as usize..(to * RATE) as usize {
            self.samples[i] += wave(i as f64 / RATE - from, &mut self.dice) as f32;
        }
    }

    /// A sung vowel: harmonics of 180 Hz, 10 ms in and out.
    fn vowel(&mut self, from: f64, to: f64, db: f64) {
        self.add(from, to, |t, _| {
            let edge = (t / 0.01).min((to - from - t) / 0.01).clamp(0.0, 1.0);
            let tone: f64 = (1..12)
                .map(|h| (std::f64::consts::TAU * 180.0 * f64::from(h) * t).sin() / f64::from(h * h))
                .sum();
            gain(db) * edge * tone
        });
    }

    /// Noise that swells and falls: broad for a breath, bright for an "s".
    fn air(&mut self, from: f64, to: f64, db: f64, bright: bool) {
        let mut last = [0.0; 2];
        self.add(from, to, |t, dice| {
            let swell = (std::f64::consts::PI * t / (to - from)).sin();
            let x = dice.next();
            let high = x - 2.0 * last[0] + last[1];
            last = [x, last[0]];
            gain(db) * swell * if bright { high } else { x + last[1] }
        });
    }
}

fn of(found: &[Found], kind: Kind) -> Vec<(f64, f64)> {
    found.iter().filter(|f| f.kind == kind).map(|f| (f.start, f.end)).collect()
}

fn near(a: f64, b: f64, by: f64) -> bool {
    (a - b).abs() <= by
}

fn song() -> Take {
    let mut take = Take::new(6.0);
    take.vowel(0.5, 1.5, -15.0);
    take.air(1.5, 1.62, -25.0, true);
    take.air(2.2, 2.6, -42.0, false);
    take.vowel(2.75, 3.6, -15.0);
    take.add(4.0, 4.003, |t, _| gain(-30.0) * (t * 9_000.0).sin());
    take.vowel(5.0, 5.6, -15.0);
    take
}

#[test]
fn a_breath_and_a_click_are_found_and_the_s_is_the_words() {
    let found = between_phrases(&song().samples, RATE, &Settings::default());
    let breaths = of(&found, Kind::Breath);
    assert_eq!(breaths.len(), 1, "{found:?}");
    assert!(near(breaths[0].0, 2.2, 0.05) && near(breaths[0].1, 2.6, 0.05), "{breaths:?}");
    let clicks = of(&found, Kind::Click);
    assert_eq!(clicks.len(), 1, "{found:?}");
    assert!(near(clicks[0].0, 4.0, 0.005) && clicks[0].1 - clicks[0].0 <= 0.015, "{clicks:?}");
    assert!(!found.iter().any(|f| f.start < 1.6 && f.end > 1.5), "the s is taken: {found:?}");
}

#[test]
fn finds_are_in_order_apart_and_inside_the_part() {
    let found = between_phrases(&song().samples, RATE, &Settings::default());
    assert!(found.windows(2).all(|w| w[0].end <= w[1].start), "{found:?}");
    assert!(
        found
            .iter()
            .all(|f| f.start < f.end && f.end <= 6.0 && (0.0..=1.0).contains(&f.sure))
    );
}

#[test]
fn sensitivity_at_nothing_leaves_a_faint_click_alone() {
    let mut take = Take::new(3.0);
    take.vowel(0.2, 1.0, -15.0);
    take.vowel(2.0, 2.8, -15.0);
    take.add(1.5, 1.502, |t, _| gain(-58.0) * (t * 9_000.0).sin());
    let count = |click_sensitivity| {
        let settings = Settings {
            click_sensitivity,
            ..Settings::default()
        };
        of(&between_phrases(&take.samples, RATE, &settings), Kind::Click).len()
    };
    assert_eq!((count(0.0), count(1.0)), (0, 1));
}

#[test]
fn headphone_bleed_is_noise() {
    let mut take = Take::new(4.0);
    take.vowel(0.2, 1.0, -12.0);
    take.vowel(1.4, 2.6, -58.0);
    take.vowel(3.0, 3.8, -12.0);
    let found = between_phrases(&take.samples, RATE, &Settings::default());
    assert_eq!(of(&found, Kind::Noise).len(), 1, "{found:?}");
    assert!(of(&found, Kind::Breath).is_empty(), "{found:?}");
}

#[test]
fn strip_silence_keeps_the_ending_and_the_consonant() {
    let mut take = Take::new(4.0);
    // A word that dies away over a second, after a soft "f".
    take.air(0.95, 1.05, -45.0, true);
    take.add(1.05, 2.05, |t, _| gain(-12.0 - 40.0 * t) * (t * 1_200.0).sin());
    let kept = sounding(&take.samples, RATE, &Settings::default());
    assert_eq!(kept.len(), 1, "{kept:?}");
    assert!(near(kept[0].0, 0.93, 0.03), "{kept:?}");
    assert!(kept[0].1 > 2.05, "{kept:?}");
}

#[test]
fn a_short_gap_is_kept_and_a_long_one_is_not() {
    let mut take = Take::new(4.0);
    take.vowel(0.5, 1.0, -15.0);
    take.vowel(1.15, 1.6, -15.0);
    take.vowel(2.6, 3.0, -15.0);
    let kept = sounding(&take.samples, RATE, &Settings::default());
    assert_eq!(kept.len(), 2, "{kept:?}");
    assert!(near(kept[0].0, 0.47, 0.01) && near(kept[0].1, 1.68, 0.02), "{kept:?}");
}

#[test]
fn a_threshold_is_obeyed() {
    let mut take = Take::new(3.0);
    take.vowel(0.5, 1.0, -15.0);
    take.vowel(2.0, 2.5, -40.0);
    let settings = Settings {
        threshold_db: Some(-30.0),
        ..Settings::default()
    };
    assert_eq!(sounding(&take.samples, RATE, &settings).len(), 1);
    assert_eq!(sounding(&take.samples, RATE, &Settings::default()).len(), 2);
}

/// Plucked notes, each cut off by the next: (start, Hz).
fn plucks(notes: &[(f64, f64)], drive: f64) -> Vec<f32> {
    let mut take = Take::new(3.0);
    for (i, (at, hz)) in notes.iter().enumerate() {
        let end = notes.get(i + 1).map_or(2.9, |n| n.0);
        take.add(*at, end, |t, dice| {
            let pick = if t < 0.004 { dice.next() * 0.3 } else { 0.0 };
            let string: f64 = (1..8)
                .map(|h| (std::f64::consts::TAU * hz * f64::from(h) * t).sin() / f64::from(h))
                .sum();
            ((string * (-t * 3.0).exp() + pick) * drive).tanh() * 0.3
        });
    }
    take.samples
}

fn found_all(samples: &[f32], notes: &[(f64, f64)], by: f64) {
    let found = attacks(samples, RATE, 0.5);
    assert_eq!(found.len(), notes.len(), "{found:?}");
    for (at, note) in found.iter().zip(notes) {
        assert!(near(*at, note.0, by), "{at} for {}: {found:?}", note.0);
    }
}

#[test]
fn every_bass_note_is_found_where_it_is_picked() {
    let notes = [(0.3, 41.2), (0.7, 41.2), (1.1, 55.0), (1.3, 49.0), (1.9, 41.2)];
    found_all(&plucks(&notes, 0.5), &notes, 0.002);
}

#[test]
fn distorted_notes_are_found_though_they_are_all_as_loud() {
    let notes = [(0.3, 82.4), (0.7, 110.0), (1.1, 98.0), (1.5, 146.8), (2.2, 82.4)];
    found_all(&plucks(&notes, 20.0), &notes, 0.006);
}

#[test]
fn a_held_note_with_vibrato_is_one_attack() {
    let mut take = Take::new(3.0);
    take.add(0.5, 2.8, |t, _| {
        let phase = std::f64::consts::TAU * 220.0 * t + 1.2 * (std::f64::consts::TAU * 5.5 * t).sin();
        0.3 * (t / 0.005).min(1.0) * (phase.sin() + 0.5 * (2.0 * phase).sin() + 0.3 * (3.0 * phase).sin())
    });
    take.samples.truncate((2.7 * RATE) as usize);
    let found = attacks(&take.samples, RATE, 0.5);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(near(found[0], 0.5, 0.002), "{found:?}");
}

#[test]
fn a_cut_goes_to_a_crossing_near_by() {
    let samples: Vec<f32> = (0..4_800)
        .map(|i| (std::f64::consts::TAU * 100.0 * f64::from(i) / RATE).cos() as f32)
        .collect();
    // A 100 Hz cosine crosses at 2.5 ms, 7.5 ms, 12.5 ms...
    let at = zero_near(&samples, RATE, 0.0115, 0.004);
    assert!(near(at, 0.0125, 0.000_03), "{at}");
    // Nothing crosses within half a millisecond of a crest: the lowest sample.
    let at = zero_near(&samples, RATE, 0.010, 0.0005);
    assert!(near(at, 0.010, 0.000_51), "{at}");
}

#[test]
fn a_quiet_crossing_is_better_than_a_nearer_loud_one() {
    let mut samples: Vec<f32> = (0..4_800).map(|i| (f64::from(i) * 0.3).sin() as f32).collect();
    samples[2_400..].fill(0.0);
    let at = zero_near(&samples, RATE, 2_380.0 / RATE, 0.002);
    assert!(at * RATE >= 2_399.0, "{at}");
}

#[test]
fn nothing_and_nonsense_are_answered() {
    let settings = Settings::default();
    for samples in [vec![], vec![0.0; 3], vec![0.0; 48_000], vec![f32::NAN; 9_000], vec![1.0; 700]] {
        for rate in [0.0, f64::NAN, 8_000.0, RATE, 192_000.0] {
            let _ = sounding(&samples, rate, &settings);
            let _ = between_phrases(&samples, rate, &settings);
            assert!(attacks(&samples, rate, 0.5).len() < 2);
            let _ = zero_near(&samples, rate, 0.5, 0.01);
        }
    }
}

#[test]
fn a_microphone_nobody_hit_is_not_played() {
    let song = song().samples;
    let hiss = Take::new(6.0).samples;
    let louder: Vec<f32> = hiss.iter().map(|x| x * 30.0).collect();
    let quieter: Vec<f32> = song.iter().map(|x| x * 0.05).collect();
    let parts = [&song, &hiss, &louder, &quieter].map(|samples| (samples.as_slice(), RATE));
    assert_eq!(played(&parts), [true, false, false, true]);
    assert_eq!(played(&parts[1..2]), [true], "alone, it is all there is");
    // Hit once in three minutes.
    let mut once = Take::new(180.0);
    once.vowel(90.0, 90.1, -20.0);
    assert_eq!(played(&[(&song, RATE), (&once.samples, RATE)]), [true, true]);
    assert_eq!(played(&[(&[0.0; 48_000], RATE)]), [false]);
}
