//! The whole path on a band made here: drums and a bass at known times,
//! listened to and laid on a song, and every bar line held to the truth.
#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a test"
)]

use project::ProjectState;
use tempo_map::{BarPosition, TimeSignature};
use time::Seconds;

use crate::{Heard, RATE, listen, stem_of, written};

/// A song in four, three from bar 9, four again from bar 13.
const CHART: &str = "Turning - Fixtures\n120bpm 4/4 #C\n\nVS 8\nC G C G C G C G\n\nCH 4\nT3/4 F G F G\n\nBR 4\nT4/4 C G C G\n";

fn add(track: &mut [f32], at: f64, seconds: f64, sound: impl Fn(f32) -> f32) {
    let start = (at * f64::from(RATE)) as usize;
    let length = (seconds * f64::from(RATE)) as usize;
    for n in 0..length {
        if let Some(sample) = track.get_mut(start + n) {
            let fade = 1.0 - n as f32 / length as f32;
            *sample += fade * sound(n as f32 / RATE as f32);
        }
    }
}

fn noise(t: f32) -> f32 {
    ((t * 12_345.678).sin() * 43_758.547).fract() * 2.0 - 1.0
}

/// How the band plays.
struct Band {
    /// The first beat of the first bar, seconds.
    from: f64,
    /// Beats in each bar.
    bars: Vec<usize>,
    /// A beat of bar `n`, seconds.
    beat: fn(usize) -> f64,
    /// Sticks before it.
    count: usize,
    snare: fn(usize) -> bool,
    kick: fn(usize) -> bool,
}

impl Band {
    /// The stems, and where every bar starts (and the last ends).
    fn play(&self) -> (Vec<(String, Vec<f32>)>, Vec<f64>) {
        let mut at = self.from;
        let mut lines = Vec::new();
        let mut beats = Vec::new();
        for (bar, pulses) in self.bars.iter().enumerate() {
            lines.push(at);
            for pulse in 0..*pulses {
                beats.push((at, pulse, bar));
                at += (self.beat)(bar);
            }
        }
        lines.push(at);
        let length = ((at + 2.0) * f64::from(RATE)) as usize;
        let silent = || vec![0.0_f32; length];
        let (mut kick, mut snare, mut hat, mut bass) = (silent(), silent(), silent(), silent());
        let tick = |track: &mut [f32], at: f64| add(track, at, 0.02, |t| 0.3 * (-t / 0.005).exp() * noise(t));
        for n in 0..self.count {
            let back = (self.count - n) as f64 * (self.beat)(0);
            tick(&mut hat, self.from - back);
        }
        for (at, pulse, bar) in beats {
            tick(&mut hat, at);
            tick(&mut hat, at + (self.beat)(bar) / 2.0);
            if (self.kick)(pulse) {
                add(&mut kick, at, 0.25, |t| {
                    0.9 * (-t / 0.03).exp() * (6.283 * (55.0 + 80.0 * (-t / 0.01).exp()) * t).sin()
                });
            }
            if pulse == 0 {
                let hz = if bar % 2 == 0 { 55.0 } else { 73.4 };
                add(&mut bass, at, 0.6, |t| 0.5 * (-t / 0.25).exp() * (6.283 * hz * t).sin());
            }
            if (self.snare)(pulse) {
                add(&mut snare, at, 0.1, |t| 0.7 * (-t / 0.025).exp() * noise(t + 0.3));
            }
        }
        let named = [("Kick", kick), ("Snare", snare), ("Hi-Hat", hat), ("Bass", bass)];
        (named.into_iter().map(|(name, samples)| (name.to_owned(), samples)).collect(), lines)
    }
}

const fn steady() -> Band {
    Band {
        from: 1.0,
        bars: Vec::new(),
        beat: |_| 0.5,
        count: 0,
        snare: |pulse| pulse % 2 == 1,
        kick: |pulse| pulse == 0,
    }
}

/// `heard` laid on `song` with bar 1 on its first place.
fn laid(heard: &Heard, song: &ProjectState) -> ProjectState {
    let beat = heard.places()[0].beat;
    song.apply_all(&heard.lay(beat, song).unwrap()).unwrap()
}

/// Where song bar `n` (from 1) is on `song`'s ruler, counted from SONGSTART.
fn bar_line(song: &ProjectState, n: usize) -> f64 {
    let start = song.marks.markers().iter().find(|marker| marker.name == "SONGSTART").unwrap().at;
    // A hair in: the marker is on the line.
    let first = song.tempo.bar_at(Seconds(start + 1e-6));
    assert_eq!(first.beat, 1, "SONGSTART is on a bar line: {first:?}");
    let bar = i32::try_from(n).unwrap() - 1 + first.bar;
    song.tempo.seconds_at_bar(BarPosition { bar, ..first_beat() }).0
}

fn first_beat() -> BarPosition {
    tempo_map::TempoMap::constant(120.0, TimeSignature::COMMON).bar_at(Seconds(0.0))
}

fn charted() -> ProjectState {
    let mut last = 1_000;
    let mut fresh = || {
        last += 1;
        last
    };
    let empty = ProjectState::default();
    let applied = chart_apply::apply(CHART, "Turning", &empty, &mut fresh).unwrap();
    empty.apply_all(&applied.actions).unwrap()
}

#[test]
fn a_chart_says_the_meter_of_every_bar() {
    let written = written(CHART).unwrap();
    assert_eq!((written.bars, written.bpm), (16, 120.0));
    assert_eq!(written.meter.to_string(), "4/4");
    let changes: Vec<String> = written.changes.iter().map(|c| format!("{} at {}", c.meter, c.bar)).collect();
    assert_eq!(changes, ["3/4 at 9", "4/4 at 13"]);
    assert!(super::written("").is_none());
}

/// The song's meters come from its chart, its bars from the recording (which
/// runs slower and slows further), and the chart's bar numbers are the song's.
#[test]
fn a_song_that_changes_meter_is_laid_from_its_chart() {
    let bars: Vec<usize> = [vec![4; 8], vec![3; 4], vec![4; 4]].concat();
    let band = Band {
        bars,
        beat: |bar| 60.0 / (118.0 - 0.2 * bar as f64),
        ..steady()
    };
    let (stems, lines) = band.play();
    let song = charted();
    let heard = listen(stems, song.chart.text.as_deref(), None).unwrap();
    let after = laid(&heard, &song);
    // An onset is found a little late, all of them alike.
    let late = bar_line(&after, 1) - lines[0];
    assert!(late.abs() < 0.03, "bar 1 is {late} s off");
    for (n, line) in lines.iter().take(16).enumerate() {
        let at = bar_line(&after, n + 1);
        assert!((at - line - late).abs() < 0.01, "bar {}: {at} against {line}", n + 1);
    }
    // The chart's sections are on the recording's bars.
    let sections: Vec<f64> = after
        .marks
        .regions()
        .iter()
        .filter(|region| region.lane == Some(chart_apply::SECTIONS_LANE))
        .map(|region| region.start)
        .collect();
    assert_eq!(sections.len(), 3);
    for (at, bar) in sections.iter().zip([1, 9, 13]) {
        assert!((at - bar_line(&after, bar)).abs() < 1e-6, "{sections:?}");
    }
    // The chart counts the bar before bar 1, so its bars are the song's.
    let page = chart_editing::page(&after, "Turning");
    assert_eq!(page.count_in, 1);
    for (bar, n) in page.bars().zip(1..) {
        assert_eq!(bar.number, n);
        assert!((bar.plays[0].0 - bar_line(&after, n as usize)).abs() < 1e-6, "{bar:?}");
    }
    assert_eq!(page.bars().count(), 16);
    let report = heard.report(heard.places()[0].beat).unwrap();
    assert_eq!(report.meters, ["4/4", "3/4 from bar 9", "4/4 from bar 13"]);
    assert!(report.meters_from_chart);
    assert_eq!(report.checks.iter().filter(|check| check.applies).count(), 3, "{:?}", report.checks);
    assert!(report.differences.iter().any(|said| said.contains("120 bpm")) || report.tempo.1 > 117.6);
}

/// Four and three by turns: counted in fours alone, another beat has the
/// kick as often.
#[test]
fn bar_one_is_found_by_the_bars_its_chart_has() {
    let turns = "!T4/4 C !T3/4 G ".repeat(8);
    let chart = format!("Turns - Fixtures\n120bpm 4/4 #C\n\nVS 16\n{turns}\n");
    let band = Band {
        from: 1.5,
        bars: [4, 3].repeat(8),
        ..steady()
    };
    let (stems, lines) = band.play();
    let heard = listen(stems, Some(&chart), None).unwrap();
    let best = &heard.places()[0];
    assert!((best.at - lines[0]).abs() < 0.03, "{:?}", heard.places());
}

#[test]
fn what_is_counted_in_is_not_bar_one() {
    let band = Band {
        from: 3.0,
        bars: vec![4; 16],
        count: 2,
        ..steady()
    };
    let (stems, lines) = band.play();
    let heard = listen(stems, None, Some(120.0)).unwrap();
    let best = &heard.places()[0];
    assert!((best.at - lines[0]).abs() < 0.03, "{best:?}");
    assert_eq!(best.because[0], "2 beats counted before it");
    // Somebody may still say otherwise, and the song keeps what they said.
    let other = heard.places()[1].clone();
    let song = ProjectState::default();
    let after = song.apply_all(&heard.lay(other.beat, &song).unwrap()).unwrap();
    assert!((after.marks.markers()[0].at - other.at).abs() < 0.03);
    // Again: the marker moves, there is still one.
    let again = laid(&heard, &after);
    assert_eq!(again.marks.markers().len(), 1);
    assert!((again.marks.markers()[0].at - lines[0]).abs() < 0.03);
}

#[test]
fn a_check_that_says_nothing_here_says_so() {
    // The kick on every beat, the snare on 1 and 2.
    let band = Band {
        bars: vec![4; 16],
        snare: |pulse| pulse < 2,
        kick: |_| true,
        ..steady()
    };
    let (stems, _) = band.play();
    let heard = listen(stems, None, Some(120.0)).unwrap();
    let report = heard.report(heard.places()[0].beat).unwrap();
    let kick = report.checks.iter().find(|check| check.name.starts_with("Kick")).unwrap();
    assert!(!kick.applies, "{kick:?}");
    assert!(report.checks[0].applies, "{:?}", report.checks);
}

#[test]
fn a_fade_past_the_written_ending_is_a_fact() {
    let play = |bars: usize| {
        let band = Band {
            bars: [vec![4; 8], vec![3; 4], vec![4; bars]].concat(),
            ..steady()
        };
        let heard = listen(band.play().0, Some(CHART), None).unwrap();
        heard.report(heard.places()[0].beat).unwrap().differences
    };
    assert_eq!(
        play(8)[0],
        "The recording goes on for 4 bars after the chart's last (16 written, 20 played)"
    );
    assert_eq!(
        play(3)[0],
        "The chart goes on for 1 bar after the recording ends (16 written, 15 played)"
    );
    assert!(play(4).is_empty(), "{:?}", play(4));
}

#[test]
fn tracks_are_the_stems_their_names_say() {
    let of = |name: &str| stem_of(name).unwrap_or_else(|| "-".into());
    for (name, stem) in [
        ("Kick In", "Kick"),
        ("Bass Drum", "Kick"),
        ("SN Top", "Snare"),
        ("Hi-Hat", "Hi-Hat"),
        ("Floor Tom", "Toms"),
        ("OH L", "Cymbals"),
        ("Drum Room", "Drums Other"),
        ("Bass DI", "Bass"),
        ("Lead Vox", "Lead Vox"),
        ("Click", "-"),
        ("Guide", "-"),
    ] {
        assert_eq!(of(name), stem, "{name}");
    }
}

#[test]
fn nothing_to_hear_a_beat_in_is_said() {
    let silent = vec![("Keys".to_owned(), vec![0.1_f32; 44_100])];
    assert!(listen(silent, None, None).unwrap_err().contains("No drums or bass"));
}
