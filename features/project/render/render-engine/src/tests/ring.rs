//! Fades against drums made of tones that each die away at a known speed.

use std::f64::consts::{LN_10, TAU};

use marker::Marks;
use render::{Fade, HitRange, HitsHeard, ListenError, ListenHits, Listening as _};
use track::{Track, TrackId};

use super::support::{RATE, Tones};
use crate::{RenderEngine, before_and_after};

const SUM: TrackId = TrackId(1);
const MIC: TrackId = TrackId(2);

/// A tone at `hz`, as loud as `peak`, 20 dB down after `fade_ms`.
#[derive(Clone, Copy)]
struct Part {
    hz: f64,
    peak: f64,
    fade_ms: f64,
}

const TOM: [Part; 3] = [
    Part {
        hz: 90.0,
        peak: 0.4,
        fade_ms: 900.0,
    },
    Part {
        hz: 600.0,
        peak: 0.15,
        fade_ms: 250.0,
    },
    Part {
        hz: 5_000.0,
        peak: 0.1,
        fade_ms: 60.0,
    },
];

/// A song of one drum: `parts` struck at each of `hits`, times its gain. Each
/// stroke stops the one before, as on a drum.
fn drum(parts: &[Part], hits: &[(f64, f64)], length: f64) -> RenderEngine {
    let mut samples = vec![0.0_f32; 2 * (length * f64::from(RATE)) as usize];
    for (n, (at, gain)) in hits.iter().enumerate() {
        let end = hits.get(n + 1).map_or(length, |next| next.0);
        let frame = |at: f64| (at * f64::from(RATE)).round() as usize;
        for i in frame(*at)..frame(end) {
            let t = (i - frame(*at)) as f64 / f64::from(RATE);
            let s: f64 = parts
                .iter()
                .map(|p| p.peak * (TAU * p.hz * t).sin() * (-t * 1000.0 * LN_10 / p.fade_ms).exp())
                .sum();
            samples[2 * i] += (s * gain) as f32;
            samples[2 * i + 1] += (s * gain) as f32;
        }
    }
    let sum = Track::new(SUM, "Tom 1");
    let mut mic = Track::new(MIC, "T1");
    mic.parent = Some(SUM);
    RenderEngine::new(Tones::new(vec![(sum, samples.clone()), (mic, samples)], Marks::default(), "."))
}

fn asked(hits: &[(f64, f64)]) -> ListenHits {
    serde_json::from_value(serde_json::json!({"sum": 1, "hits": hits.iter().map(|hit| hit.0).collect::<Vec<_>>()})).unwrap()
}

fn fade(fades: &[Fade], range: HitRange) -> &Fade {
    fades
        .iter()
        .find(|fade| fade.range == range)
        .unwrap_or_else(|| panic!("{range:?}: {fades:?}"))
}

fn near(heard: f64, known: f64, within: f64) {
    assert!((heard - known).abs() <= within, "{heard} isn't {known} within {within}");
}

#[test]
fn each_range_of_a_hit_has_its_own_fade_past_400_ms() {
    let hits = [(0.5, 1.0), (2.5, 1.0), (4.5, 1.0)];
    let heard: HitsHeard = drum(&TOM, &hits, 7.0).listen_hits(asked(&hits)).unwrap();
    near(heard.note_hz.expect("a tom has a note"), 90.0, 1.5);
    assert_eq!(heard.followed, 3);
    for fades in [&heard.fades, &heard.mics[0].fades] {
        for (range, known) in [(HitRange::Note, 900.0), (HitRange::Body, 250.0), (HitRange::Attack, 60.0)] {
            let fade = fade(fades, range);
            near(fade.fade_20db_ms.expect("it falls 20 dB"), known, known * 0.05);
            near(fade.db_per_second.unwrap(), 20_000.0 / known, 20_000.0 / known * 0.05);
        }
    }
    // The note is a tone of 0.4: its RMS is 3 dB under that (and some
    // less: two cycles of its fade, and the band's own rise).
    near(fade(&heard.fades, HitRange::Note).peak_db, 20.0 * (0.4_f64).log10() - 3.01, 0.9);
    assert_eq!(heard.sum.decay_20db_ms, None, "the averaged stretch ends at 400 ms");
    assert_eq!((heard.soft, heard.loud), (None, None), "all as loud");
}

#[test]
fn a_fade_ends_before_the_next_hit_asked_about_or_not() {
    // 600 ms apart: 590 ms of a 900 ms fade, 13.1 dB.
    let hits: Vec<(f64, f64)> = (0..6).map(|n| (0.5 + 0.6 * f64::from(n), 1.0)).collect();
    let engine = drum(&TOM, &hits, 5.0);
    let every = engine.listen_hits(asked(&hits)).unwrap();
    // Every second one asked about: those between still end a fade.
    let mut second = asked(&[hits[0], hits[2], hits[4]]);
    second.others = hits.iter().map(|hit| hit.0).collect();
    let second = engine.listen_hits(second).unwrap();
    for heard in [&every, &second] {
        let note = fade(&heard.fades, HitRange::Note);
        assert_eq!(note.fade_20db_ms, None, "{note:?}");
        // Two cycles of the note are its shortest level: 22 ms less.
        near(note.falls_db, (590.0 - 22.0) / 900.0 * 20.0, 0.7);
        near(note.db_per_second.unwrap(), 20_000.0 / 900.0, 1.2);
        near(fade(&heard.fades, HitRange::Body).fade_20db_ms.unwrap(), 250.0, 15.0);
    }
    // A roll has no room for a fade: said, not guessed.
    let roll: Vec<(f64, f64)> = (0..10).map(|n| (0.5 + 0.05 * f64::from(n), 1.0)).collect();
    let mut first = asked(&roll[..9]);
    first.others = vec![roll[9].0];
    let heard = drum(&TOM, &roll, 2.0).listen_hits(first).unwrap();
    assert_eq!((heard.followed, heard.fades.len()), (0, 0));
}

#[test]
fn a_cymbal_is_followed_for_seconds_and_has_no_note() {
    let bronze = [
        Part {
            hz: 1_100.0,
            peak: 0.05,
            fade_ms: 2_000.0,
        },
        Part {
            hz: 6_300.0,
            peak: 0.2,
            fade_ms: 4_000.0,
        },
    ];
    let hits = [(0.5, 1.0)];
    let mut request = asked(&hits);
    request.window_ms = Some(6_000.0);
    let heard = drum(&bronze, &hits, 7.0).listen_hits(request).unwrap();
    assert_eq!(heard.note_hz, None);
    near(fade(&heard.fades, HitRange::Attack).fade_20db_ms.unwrap(), 4_000.0, 100.0);
    near(fade(&heard.fades, HitRange::Body).fade_20db_ms.unwrap(), 2_000.0, 100.0);
}

#[test]
fn soft_and_loud_hits_are_read_apart() {
    let hits: Vec<(f64, f64)> = (0..8)
        .map(|n| (0.5 + 1.5 * f64::from(n), if n % 2 == 0 { 1.0 } else { 0.25 }))
        .collect();
    let heard = drum(&TOM, &hits, 13.0).listen_hits(asked(&hits)).unwrap();
    let (soft, loud) = (heard.soft.unwrap(), heard.loud.unwrap());
    assert_eq!(loud.hits, [0.5, 3.5, 6.5, 9.5]);
    assert_eq!(soft.hits, [2.0, 5.0, 8.0, 11.0]);
    near(loud.peak_db - soft.peak_db, 12.04, 0.1);
    for group in [&soft, &loud] {
        near(fade(&group.fades, HitRange::Note).fade_20db_ms.unwrap(), 900.0, 45.0);
    }
}

#[test]
fn a_change_is_read_on_the_same_hits_with_its_level_taken_out() {
    let hits: Vec<(f64, f64)> = (0..6)
        .map(|n| (0.5 + 1.5 * f64::from(n), if n % 2 == 0 { 1.0 } else { 0.25 }))
        .collect();
    // The low note dies twice as fast; everything 6 dB quieter.
    let mut shorter = TOM;
    shorter[0].fade_ms = 450.0;
    let quieter: Vec<(f64, f64)> = hits.iter().map(|(at, gain)| (*at, gain / 2.0)).collect();
    let (before, after) = (drum(&TOM, &hits, 10.0), drum(&shorter, &quieter, 10.0));
    let heard = before_and_after(&before, &after, &asked(&hits)).unwrap();
    let change = heard.change.as_ref().unwrap();
    let of = |range: HitRange| change.fades.iter().find(|fade| fade.range == range).unwrap();
    near(of(HitRange::Note).fade_20db_ms.unwrap(), -450.0, 35.0);
    near(of(HitRange::Body).fade_20db_ms.unwrap(), 0.0, 5.0);
    assert_eq!(change.after.note_hz, heard.note_hz);
    assert_eq!(change.after.soft.as_ref().unwrap().hits, heard.soft.as_ref().unwrap().hits);
    near(change.soft.as_ref().unwrap().level_db, change.loud.as_ref().unwrap().level_db, 0.1);
    // Six dB of gain and nothing else is no change but the level.
    let louder = before_and_after(&drum(&TOM, &quieter, 10.0), &before, &asked(&hits)).unwrap();
    let change = louder.change.unwrap();
    near(change.level_db, 6.02, 0.05);
    near(change.peak_db, 0.0, 0.05);
    for fade in &change.fades {
        near(fade.level_db, 0.0, 0.05);
        near(fade.fade_20db_ms.unwrap(), 0.0, 1.5);
    }
    assert!(change.head_db.iter().chain(&change.tail_db).all(|band| band.abs() < 0.1));
}

#[test]
fn names_and_changes_are_for_where_the_song_is_open() {
    let engine = drum(&TOM, &[(0.5, 1.0)], 2.0);
    let named: ListenHits = serde_json::from_str(r#"{"sum": 1, "of": {"section": "Chorus"}}"#).unwrap();
    assert!(matches!(engine.listen_hits(named), Err(ListenError::NotYet { .. })));
}
