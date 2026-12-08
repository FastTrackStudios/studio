//! Every guide sound on its own frame: the default, and what every project
//! gets. And, under `Options::old_placement` only (the reference
//! comparison's), which notes go on the early channel: old Studio's
//! renderer placed an event at the floor of `(time − block start) × 48,000`
//! in 1,024-frame blocks (`daw-standalone/src/audio_engine/render/midi.rs:50`
//! at `6985ad98f`), and float error left some a hair under their frame, a
//! frame early: a fault, reproduced only to compare with its renders.
//! Pinned against the as-opened references' measured differences:
//! markers-only's windows at 0.5, 1.0, 4.5, 8.5, 9.0 and 11.0 s; same-name's
//! seven, the worst two (7.0, 7.5 s) a click and a count; arrangements'
//! sixteen, the worst at 14.0 s an accent and a count.

use guide::{OldPlacement, Options, Section, Song, items, old_frame};
use midi_conventions::{Cue, EARLY_CHANNEL, Role, click, count};
use tempo_map::{TempoMap, TimeSignature};

/// The notes on the early channel, by role: (seconds to the millisecond,
/// note).
fn early(sections: &[(f64, f64, &str)], bpm: f64, num: u32, options: Options) -> Vec<(Role, f64, u8)> {
    let song = Song {
        sections: sections.iter().map(|(a, b, n)| Section::named(*a, *b, n)).collect(),
        start: 0.0,
        end: sections.last().unwrap().1,
        count_in: None,
    };
    let tempo = TempoMap::constant(bpm, TimeSignature::new(num, 4));
    let mut out = Vec::new();
    for written in items(&song, &tempo, &options) {
        for note in written.content.notes.values().filter(|n| n.channel == EARLY_CHANNEL) {
            let at = note.start as f64 / 960.0 * 60.0 / bpm;
            out.push((written.role, (at * 1000.0).round() / 1000.0, note.pitch));
        }
    }
    out.sort_by(|a, b| a.1.total_cmp(&b.1).then(a.2.cmp(&b.2)));
    out
}

fn reproduced() -> Options {
    Options {
        old_placement: Some(OldPlacement::REFERENCES),
        ..Options::default()
    }
}

const MARKERS_ONLY: &[(f64, f64, &str)] = &[(0.0, 8.0, "Verse 1"), (8.0, 12.0, "Bridge")];
const SAME_NAME: &[(f64, f64, &str)] = &[(0.0, 8.0, "Verse 1")];
const ARRANGEMENTS: &[(f64, f64, &str)] = &[(0.0, 4.0, "Intro"), (4.0, 12.0, "Verse 1"), (12.0, 16.0, "Chorus 1")];
/// 90 bpm in 3/4, the bridge at 16 s: announced at 14 s.
const LATE_BRIDGE: &[(f64, f64, &str)] = &[(0.0, 16.0, "Verse 1"), (16.0, 30.0, "Bridge")];

/// Every note of every item on channel 0, by default: the click (with its
/// accents), the count and the cues at the windows old Studio played a
/// frame early among them.
#[test]
fn by_default_every_click_accent_count_and_cue_is_on_its_own_frame() {
    for (sections, bpm, num) in [
        (MARKERS_ONLY, 90.0, 3),
        (SAME_NAME, 120.0, 4),
        (ARRANGEMENTS, 120.0, 4),
        (LATE_BRIDGE, 90.0, 3),
    ] {
        assert_eq!(early(sections, bpm, num, Options::default()), [], "{sections:?}");
        let song = Song {
            sections: sections.iter().map(|(a, b, n)| Section::named(*a, *b, n)).collect(),
            start: 0.0,
            end: sections.last().unwrap().1,
            count_in: None,
        };
        let roles: Vec<Role> = items(&song, &TempoMap::constant(bpm, TimeSignature::new(num, 4)), &Options::default())
            .iter()
            .map(|w| w.role)
            .collect();
        assert_eq!(roles, [Role::Click, Role::Count, Role::Guide], "every kind written");
    }
    assert_eq!(Options::default().old_placement, None);
}

#[test]
fn reproduced_markers_only_s_six_early_clicks() {
    let got = early(MARKERS_ONLY, 90.0, 3, reproduced());
    let clicks: Vec<f64> = got
        .iter()
        .map(|(role, at, note)| {
            assert_eq!((*role, *note), (Role::Click, click::BEAT));
            *at
        })
        .collect();
    assert_eq!(clicks, [0.667, 1.333, 4.667, 8.667, 9.333, 11.333]);
}

#[test]
fn reproduced_same_name_s_seven_with_a_count_under_the_two_worst() {
    let got = early(SAME_NAME, 120.0, 4, reproduced());
    assert_eq!(
        got.iter()
            .filter(|(role, _, _)| *role == Role::Click)
            .map(|(_, at, _)| *at)
            .collect::<Vec<_>>(),
        [1.5, 3.0, 3.5, 4.5, 5.5, 7.0, 7.5]
    );
    assert_eq!(
        got.iter()
            .filter(|(role, _, _)| *role == Role::Count)
            .map(|(_, at, n)| (*at, count::number(*n).unwrap()))
            .collect::<Vec<_>>(),
        [(7.0, 3), (7.5, 4)]
    );
}

#[test]
fn reproduced_arrangements_sixteen_the_worst_an_accent_and_a_count() {
    let got = early(ARRANGEMENTS, 120.0, 4, reproduced());
    let clicks: Vec<f64> = got
        .iter()
        .filter(|(role, _, _)| *role == Role::Click)
        .map(|(_, at, _)| *at)
        .collect();
    assert_eq!(clicks.len(), 16, "{clicks:?}");
    assert!(got.contains(&(Role::Click, 14.0, click::ACCENT)), "bar 8's one");
    assert!(got.contains(&(Role::Count, 14.0, count::note(1).unwrap())));
}

#[test]
fn reproduced_a_cue_old_studio_spoke_a_frame_early() {
    let got = early(
        LATE_BRIDGE,
        90.0,
        3,
        Options {
            count_out: false,
            ..reproduced()
        },
    );
    assert!(got.contains(&(Role::Guide, 14.0, Cue::Bridge.note())), "{got:?}");
}

#[test]
fn the_old_frame_is_old_studios_float_path() {
    let tempo = TempoMap::constant(90.0, TimeSignature::new(3, 4));
    // A click at 2/3 s, as the click grid works it out: 32,000 frames on,
    // which old Studio played on 31,999.
    let at = (60.0f64 / 90.0).mul_add(1.0, 0.0);
    assert_eq!(old_frame(at, 0.0, &tempo, OldPlacement::REFERENCES), 31_999);
    assert_eq!(
        old_frame(2.0, 0.0, &tempo, OldPlacement::REFERENCES),
        96_000,
        "an accent on 2 s: its own frame"
    );
}
