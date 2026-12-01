//! Which guide notes old Studio played a frame before their own, and so go
//! on the early channel: its renderer placed an event at the floor of
//! `(time − block start) × 48,000` in 1,024-frame blocks, and float error
//! left some times a hair under their frame. Pinned against the as-opened
//! references' measured differences (the new render one sample late in
//! exactly these places): markers-only's windows at 0.5, 1.0, 4.5, 8.5, 9.0
//! and 11.0 s; same-name's seven, the worst two (7.0, 7.5 s) a click and a
//! count; arrangements' sixteen, the worst at 14.0 s an accent and a count.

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

#[test]
fn markers_only_s_six_early_clicks() {
    let got = early(&[(0.0, 8.0, "Verse 1"), (8.0, 12.0, "Bridge")], 90.0, 3, Options::default());
    let clicks: Vec<f64> = got.iter().map(|(role, at, note)| {
        assert_eq!((*role, *note), (Role::Click, click::BEAT));
        *at
    }).collect();
    assert_eq!(clicks, [0.667, 1.333, 4.667, 8.667, 9.333, 11.333]);
}

#[test]
fn same_name_s_seven_with_a_count_under_the_two_worst() {
    let got = early(&[(0.0, 8.0, "Verse 1")], 120.0, 4, Options::default());
    assert_eq!(got.iter().filter(|(role, _, _)| *role == Role::Click).map(|(_, at, _)| *at).collect::<Vec<_>>(), [1.5, 3.0, 3.5, 4.5, 5.5, 7.0, 7.5]);
    assert_eq!(got.iter().filter(|(role, _, _)| *role == Role::Count).map(|(_, at, n)| (*at, count::number(*n).unwrap())).collect::<Vec<_>>(), [(7.0, 3), (7.5, 4)]);
}

#[test]
fn arrangements_sixteen_the_worst_an_accent_and_a_count() {
    let got = early(&[(0.0, 4.0, "Intro"), (4.0, 12.0, "Verse 1"), (12.0, 16.0, "Chorus 1")], 120.0, 4, Options::default());
    let clicks: Vec<f64> = got.iter().filter(|(role, _, _)| *role == Role::Click).map(|(_, at, _)| *at).collect();
    assert_eq!(clicks.len(), 16, "{clicks:?}");
    assert!(got.contains(&(Role::Click, 14.0, click::ACCENT)), "bar 8's one");
    assert!(got.contains(&(Role::Count, 14.0, count::note(1).unwrap())));
}

#[test]
fn a_cue_old_studio_spoke_a_frame_early() {
    // 90 bpm in 3/4: the bridge at 16 s, announced at 14 s.
    let got = early(&[(0.0, 16.0, "Verse 1"), (16.0, 30.0, "Bridge")], 90.0, 3, Options { count_out: false, ..Options::default() });
    assert!(got.contains(&(Role::Guide, 14.0, Cue::Bridge.note())), "{got:?}");
}

#[test]
fn the_rule_is_old_studios_float_path_and_can_be_left_off() {
    let tempo = TempoMap::constant(90.0, TimeSignature::new(3, 4));
    // A click at 2/3 s, as the click grid works it out: 32,000 frames on,
    // which old Studio played on 31,999.
    let at = (60.0f64 / 90.0).mul_add(1.0, 0.0);
    assert_eq!(old_frame(at, 0.0, &tempo, OldPlacement::REFERENCES), 31_999);
    assert_eq!(old_frame(2.0, 0.0, &tempo, OldPlacement::REFERENCES), 96_000, "an accent on 2 s: its own frame");
    let none = early(&[(0.0, 8.0, "Verse 1"), (8.0, 12.0, "Bridge")], 90.0, 3, Options { old_placement: None, ..Options::default() });
    assert!(none.is_empty(), "left off, every note on its own frame");
}
