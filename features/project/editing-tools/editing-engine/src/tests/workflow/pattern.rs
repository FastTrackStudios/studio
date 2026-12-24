//! A kit quantized to the section's own groove: a drifted hit back to its
//! slot, a hit in no slot and a section too short to learn from as Guided.
//!
//! 120 in 4/4 (a beat 0.5 s, a bar 2 s, a sixteenth 0.125 s), the section
//! from bar 2. Every bar: the kick on 1 and the "a" of 2, the snare on 2
//! and 4, each up to 5 ms off its line.

use super::*;

const START: f64 = 2.0;
const BEAT: f64 = 0.5;
const BAR: f64 = 2.0;
/// The "a" of 2, beats into the bar.
const A_OF_TWO: f64 = 1.75;
/// How late the one drifted kick is, beats: 75 ms, nearer beat 3 than its
/// own line.
const LATE: f64 = 0.15;

/// `beat` beats into the section's bar `bar` (from 0), s.
fn at(bar: i32, beat: f64) -> f64 {
    START + f64::from(bar) * BAR + beat * BEAT
}

/// `bars` bars of the groove, the "a" of 2 in `drifted` [`LATE`].
fn groove(bars: i32, drifted: i32) -> Vec<(&'static str, f64)> {
    let mut out = Vec::new();
    for bar in 0..bars {
        let off = f64::from(bar % 3 - 1) * 0.01;
        let late = if bar == drifted { LATE } else { off };
        out.extend([
            ("Kick", at(bar, off)),
            ("Snare", at(bar, 1.0 + off)),
            ("Kick", at(bar, A_OF_TWO + late)),
            ("Snare", at(bar, 3.0 + off)),
        ]);
    }
    out
}

/// A kit that plays `strokes`, its events known, its lanes set up; the
/// section named, `bars` long.
fn played(strokes: &[(&'static str, f64)], section: Option<(&str, i32)>) -> (Song, EditingEngine) {
    let length = 20.0;
    let (mut kick, mut snare) = (silence(length, 1), silence(length, 2));
    for (n, (class, at)) in strokes.iter().enumerate() {
        match *class {
            "Kick" => strike(&mut kick, *at, 60.0, 0.8, 0.20, 10 + n as u64),
            _ => strike(&mut snare, *at, 200.0, 0.7, 0.20, 10 + n as u64),
        }
    }
    let mut drums = EditGroup::new(GROUP, "Drums", edit_classes_dsp::presets::drums());
    drums.tracks = vec![
        GroupTrack::new(TrackId(1), [ClassLabel::new("Kick")]),
        GroupTrack::new(TrackId(2), [ClassLabel::new("Snare")]),
    ];
    let mut editing = Editing::default().apply(&EditingAction::AddEditGroup { group: drums }).unwrap();
    for (class, at) in strokes {
        let event = crate::detect::by_hand(&ClassLabel::new(*class), *at, "");
        editing = editing.apply(&EditingAction::AddEvent { id: GROUP, event }).unwrap();
    }
    let sections = section.map(|(name, bars)| editing::Section {
        name: name.into(),
        span: editing::Span {
            from: START,
            to: at(bars, 0.0),
        },
    });
    let song = Song {
        editing,
        tracks: Tracks::from_tracks([Track::new(TrackId(1), "Kick In"), Track::new(TrackId(2), "Snare Top")]),
        items: Items::from_items([audio_item(1, 1, "kick.wav", length), audio_item(2, 2, "snare.wav", length)]),
        sections: sections.into_iter().collect(),
        ..Song::default()
    };
    let engine = EditingEngine::new(Memory::with([("kick.wav", kick), ("snare.wav", snare)]));
    let (song, ..) = run(
        &engine,
        &song,
        EditRequest::SetUpLanes {
            group: GROUP,
            reset: false,
        },
    );
    (song, engine)
}

fn to(target: Target) -> EditRequest {
    EditRequest::QuantizeEvents {
        group: GROUP,
        place: Where::everywhere(),
        settings: Patch {
            grid: Some(16),
            target: Some(target),
            strength: Some(1.0),
            tolerance_ms: Some(0.5),
            ..Patch::default()
        },
        lock: None,
        plan: Vec::new(),
    }
}

/// Where the stroke recorded at `recorded` plays in `song`.
fn now(song: &Song, recorded: f64) -> f64 {
    let event = group(song)
        .events
        .into_iter()
        .find(|e| (e.at - recorded).abs() < 1e-9)
        .expect("a stroke there");
    plays(song, &event.id)
}

#[test]
fn a_hit_nearer_the_wrong_sixteenth_goes_to_its_slot_s_line() {
    let late = at(4, A_OF_TWO + LATE);
    // By its section, and by the run of bars it is in where there is none.
    for section in [Some(("Verse", 8)), None] {
        let (song, engine) = played(&groove(8, 4), section);
        let (nearest, ..) = run(&engine, &song, to(Target::Grid));
        assert!((now(&nearest, late) - at(4, 2.0)).abs() < 1e-6, "the grid takes it to beat 3");
        let (edited, outcome, _) = run(&engine, &song, to(Target::Pattern));
        assert!(
            (now(&edited, late) - at(4, A_OF_TWO)).abs() < 1e-6,
            "{section:?}: at {}",
            now(&edited, late)
        );
        for (class, struck) in groove(8, -1) {
            let line = (struck / 0.125).round() * 0.125;
            let drifted = (line - at(4, A_OF_TWO)).abs() < 1e-6;
            assert!(drifted || (now(&edited, struck) - line).abs() < 1e-6, "{class} struck at {struck}");
        }
        assert!(outcome.report.notes.is_empty(), "{:?}", outcome.report.notes);
        // Learned from the recording: an edit doesn't change the lines.
        let again = engine.edit(edited, to(Target::Pattern)).unwrap();
        assert_eq!(again.report.moved, 0, "{:?}", again.report);
    }
}

#[test]
fn a_hit_in_no_slot_is_as_guided() {
    // Two snares the section plays once: 10 ms off a sixteenth, and 50 ms
    // off any.
    let (near, far) = (at(5, 3.52), at(2, 2.1));
    let mut strokes = groove(8, -1);
    strokes.extend([("Snare", near), ("Snare", far)]);
    let (song, engine) = played(&strokes, Some(("Verse", 8)));
    let (pattern, said, _) = run(&engine, &song, to(Target::Pattern));
    let (guided, guided_said, _) = run(&engine, &song, to(Target::Guided));
    assert!((now(&pattern, near) - at(5, 3.5)).abs() < 1e-6, "plainly near its line");
    assert!((now(&pattern, far) - far).abs() < 1e-6, "left as played");
    for (_, struck) in &strokes {
        assert!((now(&pattern, *struck) - now(&guided, *struck)).abs() < 1e-9, "struck at {struck}");
    }
    assert_eq!(said.report.notes, guided_said.report.notes);
    assert_eq!(said.report.notes.len(), 1, "{:?}", said.report.notes);
}

#[test]
fn too_few_bars_are_quantized_as_guided_and_said() {
    let (song, engine) = played(&groove(2, 1), Some(("Tag", 2)));
    let late = at(1, A_OF_TWO + LATE);
    let (edited, outcome, _) = run(&engine, &song, to(Target::Pattern));
    assert!((now(&edited, late) - late).abs() < 1e-6, "near no line, so left");
    assert!(
        (now(&edited, at(0, 1.0 - 0.01)) - at(0, 1.0)).abs() < 1e-6,
        "near its line, so on it"
    );
    let said = outcome.report.notes.iter().filter(|n| n.starts_with("Tag: too few bars")).count();
    assert_eq!(said, 1, "{:?}", outcome.report.notes);
}
