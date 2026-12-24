//! Each tool on a material with no drum words: two tracks of a plain click
//! (`Click A`, `Click B`), one class `Click`, the plain preset. Nothing in
//! the tools depends on what the drums preset calls things.

use editing::{ClassLabel, Preset, Settings};
use vocal_leveling_dsp::events::{Event, Ride};

use crate::comp::{Candidate, Reference, Strike, rank};
use crate::fills::{Bank, Beat, FillRules, GroupEvent, fills, grid_scan, moments, weights};
use crate::groove::{Groove, Hit};
use crate::level::owned;
use crate::quantize::{hold_gestures, lock_in_order};
use crate::seam::{Source, best};
use crate::written::align;

/// A click every half second for `n` beats, `late` seconds behind.
fn clicks(n: u32, late: f64) -> Vec<f64> {
    (0..n).map(|i| f64::from(i).mul_add(0.5, late)).collect()
}

fn line(t: f64) -> f64 {
    (t * 4.0).round() / 4.0
}

#[test]
fn fills_and_moments_on_two_click_tracks() {
    let plain = Preset::plain();
    // A label the preset doesn't know is in the last bank: no drum words.
    let bank = Bank::of(&plain, "Click");
    assert_eq!(bank, Bank(Bank::LAST));
    let a: Vec<GroupEvent> = clicks(8, 0.0)
        .into_iter()
        .map(|time| GroupEvent { time, relative_db: 0.0 })
        .collect();
    let b: Vec<GroupEvent> = clicks(8, 0.004)
        .into_iter()
        .map(|time| GroupEvent { time, relative_db: -3.0 })
        .collect();
    let group = [("Click A".to_owned(), bank, a), ("Click B".to_owned(), bank, b)];
    let all = moments(&group, None);
    assert_eq!(all.len(), 8, "the two tracks' clicks 4 ms apart are one moment each");
    assert_eq!(all[0].classes, ["Click A", "Click B"]);
    let scanned = grid_scan(
        &[
            GroupEvent {
                time: 0.99,
                relative_db: -9.0,
            },
            GroupEvent {
                time: 1.01,
                relative_db: 0.0,
            },
        ],
        line,
        0.03,
    );
    assert_eq!(scanned.len(), 1);
    let settings = Settings {
        lead: Some(ClassLabel::new("Click B")),
        ..Settings::default()
    };
    assert!(weights(&all, &settings).iter().all(|w| *w > 900.0), "the lead's moments weigh most");

    // Twelve bars of one click a beat, then one beat of four: busier, a fill.
    let beats: Vec<Beat> = (0..48)
        .map(|i| Beat {
            start: f64::from(i) * 0.5,
            length: 0.5,
            in_bar: i % 4,
        })
        .collect();
    let mut hits: Vec<(Bank, f64)> = beats
        .iter()
        .enumerate()
        .filter(|(i, _)| *i != 30)
        .map(|(_, b)| (bank, b.start))
        .collect();
    hits.extend((0..4).map(|k| (bank, f64::from(k).mul_add(0.125, beats[30].start))));
    let found = fills(&hits, &beats, &FillRules::plain());
    assert_eq!(found.len(), 1, "{found:?}");
    // No bank is special: busier, and a different pattern; no arrival word.
    assert_eq!(found[0].why, ["busier", "different"]);
}

#[test]
fn quantize_on_two_click_tracks() {
    // Click A loud, Click B a gesture after: held to Click A's shift.
    let pairs = [(1.0, Some(1.01)), (1.02, Some(1.0))];
    let held = hold_gestures(&pairs, &[0.0, -6.0]);
    assert!((held[1].1.expect("moved") - 1.03).abs() < 1e-9, "{held:?}");
    // A dragging run of clicks keeps one click a line.
    let run: Vec<f64> = (0..6).map(|k| f64::from(k).mul_add(0.25, 1.0 + f64::from(k) * 0.02)).collect();
    let locked = lock_in_order(&run, 0.25, line);
    for (k, (_, to)) in locked.iter().enumerate() {
        assert!(
            (to - f64::from(u32::try_from(k).expect("small")).mul_add(0.25, 1.0)).abs() < 1e-9,
            "{locked:?}"
        );
    }
}

#[test]
fn groove_on_a_click_class() {
    const CLICK: usize = 0;
    let hits: Vec<Hit> = (1..=8)
        .flat_map(|bar| {
            (0..4).map(move |beat| Hit {
                class: CLICK,
                bar,
                beat: f64::from(beat) + 0.03,
            })
        })
        .collect();
    let g = Groove::learn(&hits, 4.0, 1, 8).expect("a groove");
    let lines: Vec<f64> = g.slots.iter().map(|s| s.line).collect();
    assert_eq!(lines, [0.0, 1.0, 2.0, 3.0]);
}

#[test]
fn written_and_comp_on_clicks() {
    let notes = clicks(8, 0.0);
    let played = clicks(8, 0.01);
    let aligned = align(&played, &notes, 0.125, |_| 0.0);
    assert!(aligned.notes.iter().zip(&notes).all(|(a, n)| *a == Some(*n)));

    let strike = |t: f64| Strike { class: "Click".into(), t };
    let tight = Candidate {
        take: "Click A".into(),
        hits: played.iter().map(|t| strike(*t)).collect(),
    };
    let loose = Candidate {
        take: "Click B".into(),
        hits: notes
            .iter()
            .enumerate()
            .map(|(k, t)| strike(t + if k % 2 == 0 { 0.02 } else { -0.02 }))
            .collect(),
    };
    let written: Vec<Strike> = notes.iter().map(|t| strike(*t)).collect();
    let ranked = rank(&[loose, tight], &written, &line, Reference::Part);
    assert_eq!(ranked[0].take, "Click A", "{ranked:?}");
}

#[test]
fn seam_and_level_on_clicks() {
    // One click track, the same on both sides: the nearer of two cuts.
    let rate = 48_000.0;
    let mut audio = vec![0.0_f32; 48_000];
    for at in [14_400_usize, 33_600] {
        for (i, s) in audio.iter_mut().skip(at).take(240).enumerate() {
            *s = if i < 24 { 0.9 } else { 0.0 };
        }
    }
    let sources = [Source {
        out: &audio,
        incoming: &audio,
    }];
    let cut = best(&sources, rate, &[0.298, 0.698], (0.65, 0.5)).expect("a cut");
    assert!((cut.at - 0.698).abs() < 1e-9, "{cut:?}");

    let ride = Ride {
        amount: 1.0,
        max_gain_db: 12.0,
        max_cut_db: 12.0,
        lead_s: 0.004,
        ramp_s: 0.001,
        least_db: 0.1,
    };
    let events: Vec<Event> = clicks(4, 1.0)
        .into_iter()
        .map(|t_s| Event {
            t_s,
            level_db: -12.0,
            rides: true,
        })
        .collect();
    assert_eq!(owned(&events, &[(1.2, 1.7)], &ride), [(1.495, 1.995)]);
}
