//! What REAPER plays of a track, from plain values.

use clap_extensions::timeline::{Control, TempoShape};

use crate::read::{Ctrl, Item, Marker, Note, control_of, tempo_of, timeline_of};

/// 120 bpm: a quarter note is half a second.
fn note(start_qn: f64, end_qn: f64, key: u8) -> Note {
    Note {
        start_qn,
        end_qn,
        start_seconds: start_qn / 2.0,
        end_seconds: end_qn / 2.0,
        channel: 0,
        key,
        velocity: 90,
        muted: false,
    }
}

fn item(start_qn: f64, end_qn: f64, notes: Vec<Note>) -> Item {
    Item {
        start_qn,
        end_qn,
        muted: false,
        repeat_qn: None,
        notes,
        ctrls: Vec::new(),
    }
}

/// An item looping a source of `period` QN.
fn looped(start_qn: f64, end_qn: f64, period: f64, notes: Vec<Note>) -> Item {
    Item {
        repeat_qn: Some(period),
        ..item(start_qn, end_qn, notes)
    }
}

#[test]
fn a_track_plays_its_items_notes_sorted_from_every_item() {
    let items = [
        item(4.0, 8.0, vec![note(6.0, 7.0, 64), note(4.0, 6.0, 62)]),
        item(0.0, 4.0, vec![note(0.0, 2.0, 60)]),
    ];
    let t = timeline_of(&items, tempo_of(&[], 120.0), None, 3);
    let starts: Vec<(f64, u8)> = t.notes.iter().map(|n| (n.start_qn, n.key)).collect();
    assert_eq!(starts, vec![(0.0, 60), (4.0, 62), (6.0, 64)]);
    assert_eq!(t.revision, 3);
    assert!((t.end_qn - 7.0).abs() < 1e-12);
    assert!(
        t.notes
            .iter()
            .all(|n| n.note_id == -1 && n.release_velocity == 64 && n.articulation.is_none())
    );
}

#[test]
fn what_reaper_mutes_or_leaves_outside_an_item_plays_nothing() {
    let mut muted_note = note(1.0, 2.0, 61);
    muted_note.muted = true;
    let mut muted_item = item(8.0, 12.0, vec![note(8.0, 9.0, 70)]);
    muted_item.muted = true;
    let items = [
        // Before the item's start, and at its end: nothing.
        item(2.0, 4.0, vec![note(1.0, 3.0, 50), note(4.0, 5.0, 52), note(2.0, 3.0, 51)]),
        item(0.0, 2.0, vec![muted_note]),
        muted_item,
    ];
    let t = timeline_of(&items, tempo_of(&[], 120.0), None, 1);
    assert_eq!(t.notes.iter().map(|n| n.key).collect::<Vec<_>>(), vec![51]);
}

#[test]
fn a_note_running_past_its_items_end_stops_there_in_both_time_bases() {
    let t = timeline_of(&[item(0.0, 3.0, vec![note(2.0, 6.0, 60)])], tempo_of(&[], 120.0), None, 1);
    let n = t.notes[0];
    assert!((n.end_qn - 3.0).abs() < 1e-12, "{n:?}");
    assert!((n.end_seconds - 1.5).abs() < 1e-12, "{n:?}");
}

#[test]
fn a_controller_plays_from_inside_its_item() {
    let ctrl = |qn: f64, value: u8| Ctrl {
        qn,
        seconds: qn / 2.0,
        channel: 0,
        control: Control::Cc { controller: 1, value },
        muted: false,
    };
    let mut it = item(1.0, 4.0, Vec::new());
    it.ctrls = vec![ctrl(3.0, 70), ctrl(0.5, 10), ctrl(1.0, 100)];
    let t = timeline_of(&[it], tempo_of(&[], 120.0), None, 1);
    let values: Vec<Control> = t.ctrls.iter().map(|c| c.control).collect();
    assert_eq!(
        values,
        vec![Control::Cc { controller: 1, value: 100 }, Control::Cc { controller: 1, value: 70 }]
    );
}

#[test]
fn reapers_channel_messages_are_the_timelines_controls() {
    assert_eq!(control_of(0xB0, 1, 100), Some(Control::Cc { controller: 1, value: 100 }));
    assert_eq!(control_of(0xE0, 0, 64), Some(Control::PitchBend(8192)), "centre");
    assert_eq!(control_of(0xE0, 127, 127), Some(Control::PitchBend(16383)));
    assert_eq!(control_of(0xD0, 33, 0), Some(Control::ChannelPressure(33)));
    assert_eq!(control_of(0xA0, 60, 12), Some(Control::PolyPressure { key: 60, value: 12 }));
    assert_eq!(control_of(0xC0, 5, 0), Some(Control::Program(5)));
    assert_eq!(control_of(0xF0, 0, 0), None, "sysex");
}

#[test]
fn the_tempo_map_starts_at_zero_and_carries_its_time_signature() {
    assert_eq!(tempo_of(&[], 96.0).len(), 1);
    assert!((tempo_of(&[], 96.0)[0].bpm - 96.0).abs() < 1e-12, "no markers: the project's tempo");
    let markers = [
        Marker {
            qn: 4.0,
            seconds: 2.0,
            bpm: 120.0,
            numerator: 3,
            denominator: 4,
            linear: true,
        },
        Marker {
            qn: 7.0,
            seconds: 3.5,
            bpm: 90.0,
            numerator: 0,
            denominator: 0,
            linear: false,
        },
    ];
    let tempo = tempo_of(&markers, 120.0);
    assert_eq!(tempo.len(), 3, "a point at 0 before the first marker");
    assert!((tempo[0].qn).abs() < 1e-12 && (tempo[0].bpm - 120.0).abs() < 1e-12);
    assert_eq!((tempo[1].numerator, tempo[1].denominator, tempo[1].shape), (3, 4, TempoShape::Ramp));
    assert_eq!(
        (tempo[2].numerator, tempo[2].denominator, tempo[2].shape),
        (3, 4, TempoShape::Step),
        "unchanged: carried"
    );
}

#[test]
fn a_looped_item_plays_its_source_again_every_source_length_to_its_end() {
    let t = timeline_of(
        &[looped(0.0, 10.0, 4.0, vec![note(0.0, 1.0, 60), note(2.0, 3.0, 62)])],
        tempo_of(&[], 120.0),
        None,
        1,
    );
    let played: Vec<(f64, f64, u8)> = t.notes.iter().map(|n| (n.start_qn, n.start_seconds, n.key)).collect();
    assert_eq!(
        played,
        vec![(0.0, 0.0, 60), (2.0, 1.0, 62), (4.0, 2.0, 60), (6.0, 3.0, 62), (8.0, 4.0, 60)],
        "the pass at 10 is past its end"
    );
}

#[test]
fn a_looped_item_entered_past_its_sources_start_plays_the_skipped_notes_in_later_passes() {
    // The item starts 1 QN into its source: the note at 0.5 isn't heard in
    // the first pass, but is in each later one.
    let t = timeline_of(
        &[looped(1.0, 9.0, 4.0, vec![note(0.5, 0.75, 60), note(2.0, 3.0, 62)])],
        tempo_of(&[], 120.0),
        None,
        1,
    );
    let played: Vec<(f64, u8)> = t.notes.iter().map(|n| (n.start_qn, n.key)).collect();
    assert_eq!(played, vec![(2.0, 62), (4.5, 60), (6.0, 62), (8.5, 60)]);
}

#[test]
fn a_looped_items_last_pass_stops_at_its_end_in_both_time_bases() {
    let t = timeline_of(&[looped(0.0, 5.0, 4.0, vec![note(0.0, 2.0, 60)])], tempo_of(&[], 120.0), None, 1);
    let last = t.notes.last().copied().expect("two passes");
    assert_eq!(t.notes.len(), 2);
    assert!((last.start_qn - 4.0).abs() < 1e-12 && (last.end_qn - 5.0).abs() < 1e-12, "{last:?}");
    assert!((last.end_seconds - 2.5).abs() < 1e-12, "{last:?}");
}

#[test]
fn a_looped_items_controllers_repeat_with_its_notes() {
    let mut it = looped(0.0, 8.0, 4.0, Vec::new());
    it.ctrls = vec![Ctrl {
        qn: 1.0,
        seconds: 0.5,
        channel: 0,
        control: Control::Cc { controller: 1, value: 90 },
        muted: false,
    }];
    let t = timeline_of(&[it], tempo_of(&[], 120.0), None, 1);
    let at: Vec<(f64, f64)> = t.ctrls.iter().map(|c| (c.qn, c.seconds)).collect();
    assert_eq!(at, vec![(1.0, 0.5), (5.0, 2.5)]);
}
