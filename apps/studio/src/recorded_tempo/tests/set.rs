//! A whole set prepared, each song its own way: the meters of a set (four,
//! three, six eight, four and three by turns), a count-in, a band that slows
//! down, an ending the recording fades past. From each song's stems and its
//! chart come its bars, bar 1, its sections and its words on screen as they
//! are sung.

use project::ProjectState;

use super::{add, noise};

const RATE: f64 = recording_tempo::RATE as f64;

/// A song of the set: its chart, and how the band played it.
struct Song {
    name: &'static str,
    chart: String,
    /// The first beat of bar 1, seconds.
    from: f64,
    /// Sticks before it.
    count: u32,
    /// Beats of each bar as felt (six eight in two).
    bars: Vec<usize>,
    /// A beat of bar `n`, seconds.
    beat: fn(usize) -> f64,
    /// Which bars (from 1) the lines are sung from.
    lines: Vec<usize>,
}

/// Verse and chorus, `bars` each, two lines in each; `chords` one bar's.
fn chart(name: &str, head: &str, verse: &str, chorus: &str) -> String {
    let words = |a: &str, b: &str| format!("[lyrics lrc]\n@1 {a}\n@5 {b}\n");
    format!(
        "{name} - Fixtures\n{head} #C\n\nVS 8\n{verse}\n{}\nCH 8\n{chorus}\n{}",
        words("First of all", "Then again"),
        words("All of us", "One more time")
    )
}

fn set() -> Vec<Song> {
    let plain = "C G C G C G C G";
    let sung = || vec![1, 5, 9, 13];
    let turns: Vec<String> = (0..8)
        .map(|bar| if bar % 2 == 0 { "!T4/4 C".into() } else { "!T3/4 G".into() })
        .collect();
    let turns = turns.join(" ");
    vec![
        Song {
            name: "Straight",
            chart: chart("Straight", "104bpm 4/4", plain, plain),
            from: 0.8,
            count: 0,
            bars: vec![4; 16],
            beat: |_| 60.0 / 104.0,
            lines: sung(),
        },
        Song {
            name: "Waltz",
            chart: chart("Waltz", "138bpm 3/4", plain, plain),
            from: 2.0,
            count: 3,
            bars: vec![3; 16],
            // A rallentando all the way.
            beat: |bar| 60.0 / (138.0 - 0.3 * bar as f64),
            lines: sung(),
        },
        Song {
            name: "Jig",
            chart: chart("Jig", "72bpm 6/8", plain, plain),
            from: 1.1,
            count: 0,
            bars: vec![2; 16],
            beat: |_| 60.0 / 72.0,
            lines: sung(),
        },
        Song {
            name: "Turns",
            chart: chart("Turns", "120bpm 4/4", &turns, &turns),
            from: 1.5,
            count: 0,
            bars: [4, 3].repeat(8),
            beat: |_| 60.0 / 118.0,
            lines: sung(),
        },
        Song {
            name: "Fades",
            chart: chart("Fades", "96bpm 4/4", plain, plain),
            from: 0.5,
            count: 0,
            // Four bars more than the band's own ending.
            bars: vec![4; 20],
            beat: |_| 60.0 / 96.0,
            lines: sung(),
        },
    ]
}

/// The stems, and where every bar starts.
fn play(song: &Song) -> (Vec<(String, Vec<f32>)>, Vec<f64>) {
    let mut beats = Vec::new();
    let mut starts = Vec::new();
    let mut at = song.from;
    for (bar, pulses) in song.bars.iter().enumerate() {
        starts.push(at);
        for pulse in 0..*pulses {
            beats.push((at, pulse, bar));
            at += (song.beat)(bar);
        }
    }
    let put = |track: &mut Vec<f32>, at: f64, seconds: f64, sound: &dyn Fn(f32) -> f32| add_at(track, at, seconds, sound);
    let silent = || vec![0.0_f32; ((at + 2.0) * RATE) as usize];
    let (mut kick, mut snare, mut hat, mut bass) = (silent(), silent(), silent(), silent());
    let tick = |t: f32| 0.3 * (-t / 0.005).exp() * noise(t);
    for n in 1..=song.count {
        put(&mut hat, song.from - f64::from(n) * (song.beat)(0), 0.02, &tick);
    }
    let compound = song.chart.contains("6/8");
    for (at, pulse, bar) in beats {
        let split = if compound { 3 } else { 2 };
        for part in 0..split {
            put(&mut hat, at + (song.beat)(bar) * f64::from(part) / f64::from(split), 0.02, &tick);
        }
        if pulse == 0 {
            put(&mut kick, at, 0.25, &|t| 0.9 * (-t / 0.03).exp() * (380.0 * t).sin());
            let hz = if bar % 2 == 0 { 345.0 } else { 461.0 };
            put(&mut bass, at, 0.6, &|t| 0.5 * (-t / 0.25).exp() * (hz * t).sin());
        } else if pulse % 2 == 1 {
            put(&mut snare, at, 0.1, &|t| 0.7 * (-t / 0.025).exp() * noise(t + 0.3));
        }
    }
    let stems = [("Kick", kick), ("Snare", snare), ("Hi-Hat", hat), ("Bass", bass)];
    (
        stems.into_iter().map(|(name, samples)| (name.to_owned(), samples)).collect(),
        starts,
    )
}

/// `super::add` at the rate a song is listened to at.
fn add_at(track: &mut [f32], at: f64, seconds: f64, sound: &dyn Fn(f32) -> f32) {
    let scale = RATE / f64::from(super::RATE);
    add(track, at * scale, seconds * scale, |t| sound(t / scale as f32));
}

/// What is wrong with `song` once it's prepared, in words.
fn prepared(song: &Song) -> Vec<String> {
    let mut wrong = Vec::new();
    let mut check = |ok: bool, what: String| {
        if !ok {
            wrong.push(format!("{}: {what}", song.name));
        }
    };
    let mut last = 1_000;
    let mut fresh = || {
        last += 1;
        last
    };
    let empty = ProjectState::default();
    let applied = chart_apply::apply(&song.chart, song.name, &empty, &mut fresh).expect("the chart reads");
    let charted = empty.apply_all(&applied.actions).expect("on the song");
    let (stems, starts) = play(song);
    let heard = recording_tempo::listen(stems, Some(&song.chart), None).expect("a beat");
    let one = heard.places().remove(0);
    check(
        (one.at - song.from).abs() < 0.03,
        format!("bar 1 at {:.3}, not {:.3}: {:?}", one.at, song.from, one.because),
    );
    let laid = charted.apply_all(&heard.lay(one.beat, &charted).expect("a map")).expect("laid");

    // Every bar of the chart is on the recording's, and so is its number.
    let page = chart_editing::page(&laid, song.name);
    let bars: Vec<(u32, f64)> = page.bars().map(|bar| (bar.number, bar.plays[0].0)).collect();
    check(bars.len() == 16, format!("{} bars in the chart", bars.len()));
    for ((number, at), (n, start)) in bars.iter().zip(starts.iter().enumerate()) {
        check(*number as usize == n + 1, format!("bar {} is called {number}", n + 1));
        check((at - start).abs() < 0.04, format!("bar {number} at {at:.3}, not {start:.3}"));
    }
    // The words: each line on screen as it is sung, and its section with it.
    let words = crate::screen::lyrics_of(&page);
    for (line, bar) in song.lines.iter().enumerate() {
        let sung = starts[bar - 1];
        check(words.line_lit(sung) == Some(line), format!("line {line} isn't lit at bar {bar}"));
        let before = words.line_lit(sung - 0.6);
        check(before == line.checked_sub(1), format!("{before:?} is lit before line {line}"));
        check(words.section_at(sung) == Some(line / 2), format!("line {line}'s section"));
    }
    let differences = heard.report(one.beat).expect("measured").differences;
    let fades = song.bars.len() > 16;
    check(
        differences
            .iter()
            .any(|said| said.contains("goes on for 4 bars after the chart's last"))
            == fades,
        format!("{differences:?}"),
    );
    wrong
}

#[test]
fn a_whole_set_is_prepared_across_its_meters() {
    let wrong: Vec<String> = std::thread::scope(|threads| {
        let songs = set();
        let each: Vec<_> = songs.into_iter().map(|song| threads.spawn(move || prepared(&song))).collect();
        each.into_iter().flat_map(|song| song.join().expect("prepared")).collect()
    });
    assert!(wrong.is_empty(), "{wrong:#?}");
}
