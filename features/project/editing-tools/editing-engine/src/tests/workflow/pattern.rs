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

#[test]
fn every_section_of_a_name_is_quantized() {
    let strokes: Vec<(&'static str, f64)> = (0..32).map(|n| ("Kick", 1.0 + f64::from(n) * 0.5 + 0.012)).collect();
    let (mut song, engine) = played(&strokes, None);
    let chorus = |from, to| editing::Section {
        name: "Chorus".into(),
        span: editing::Span { from, to },
    };
    song.sections = vec![chorus(2.9, 4.9), chorus(8.9, 10.9)];
    let EditRequest::QuantizeEvents { settings, .. } = to(Target::Grid) else {
        unreachable!()
    };
    let (after, ..) = run(
        &engine,
        &song,
        EditRequest::QuantizeEvents {
            group: GROUP,
            place: Where {
                spans: Vec::new(),
                sections: vec!["Chorus".into()],
            },
            settings,
            lock: None,
            plan: Vec::new(),
        },
    );
    for (_, at) in &strokes {
        let line = at - 0.012;
        let inside = (2.9..4.9).contains(at) || (8.9..10.9).contains(at);
        let expected = if inside { line } else { *at };
        assert!((now(&after, *at) - expected).abs() < 0.002, "{at}: {}", now(&after, *at));
    }
}

/// A shaker on sixteenths, every fourth accented, and a tambourine twice as
/// loud on the same ones, each on its own track: every stroke of both found.
#[test]
fn overdubbed_percussion_keeps_its_soft_strokes_beside_a_louder_part() {
    let length = 10.0;
    let (mut shaker, mut tambourine) = (silence(length, 1), silence(length, 2));
    let strokes = 64;
    for n in 0..strokes {
        let at = 1.0 + f64::from(n) * 0.125;
        let soft = if n % 4 == 0 { 0.25 } else { 0.09 };
        strike(&mut shaker, at, 5000.0, soft, 0.06, 10 + n as u64);
        strike(&mut tambourine, at + 0.004, 3000.0, 0.5, 0.06, 200 + n as u64);
    }
    let folder = |id, name: &str, parent: Option<u64>| Track {
        parent: parent.map(TrackId),
        ..Track::new(TrackId(id), name)
    };
    let song = Song {
        tracks: Tracks::from_tracks([
            folder(1, "Percussion", None),
            folder(2, "Shaker", Some(1)),
            folder(3, "Tambourine", Some(1)),
        ]),
        items: Items::from_items([audio_item(1, 2, "shaker.wav", length), audio_item(2, 3, "tambourine.wav", length)]),
        ..Song::default()
    };
    let engine = EditingEngine::new(Memory::with([("shaker.wav", shaker), ("tambourine.wav", tambourine)]));
    let set_up = EditRequest::SetUpKit {
        group: GROUP,
        folder: Some(TrackId(1)),
    };
    let (song, outcome, _) = run(&engine, &song, set_up);
    assert!(
        outcome
            .report
            .notes
            .iter()
            .any(|note| note.contains("Shaker (Shaker), Tambourine (Tambourine)")),
        "{:?}",
        outcome.report.notes
    );
    let detect = EditRequest::Detect {
        group: GROUP,
        span: None,
        classes: Vec::new(),
        all_takes: false,
        settings: editing::DetectPatch::default(),
    };
    let (song, ..) = run(&engine, &song, detect);
    for class in ["Shaker", "Tambourine"] {
        let found = group(&song).events.iter().filter(|e| e.class.0 == class).count();
        assert_eq!(found, strokes as usize, "{class}");
    }
}

/// `tracks` of percussion (an id, a name, what it recorded) under a folder
/// of their own, set up as one group and heard; what was said on the way.
fn heard_percussion(tracks: Vec<(u64, &'static str, Vec<f32>)>, settings: editing::DetectPatch) -> (Song, Vec<String>) {
    let folder = Track::new(TrackId(1), "Percussion");
    let part = |(id, name, _): &(u64, &'static str, Vec<f32>)| Track {
        parent: Some(TrackId(1)),
        ..Track::new(TrackId(*id), *name)
    };
    let items = tracks.iter().map(|(id, name, samples)| {
        let length = samples.len() as f64 / f64::from(RATE);
        audio_item(*id, *id, name, length)
    });
    let song = Song {
        items: Items::from_items(items),
        tracks: Tracks::from_tracks([folder].into_iter().chain(tracks.iter().map(part))),
        ..Song::default()
    };
    let engine = EditingEngine::new(Memory::with(tracks.into_iter().map(|(_, name, samples)| (name, samples))));
    let set_up = EditRequest::SetUpKit {
        group: GROUP,
        folder: Some(TrackId(1)),
    };
    let (song, outcome, _) = run(&engine, &song, set_up);
    let detect = EditRequest::Detect {
        group: GROUP,
        span: None,
        classes: Vec::new(),
        all_takes: false,
        settings,
    };
    (run(&engine, &song, detect).0, outcome.report.notes)
}

/// `length` seconds with a shaker's stroke at each of `at`.
fn shaken(length: f64, seed: u64, at: impl IntoIterator<Item = f64>) -> Vec<f32> {
    let mut samples = silence(length, seed);
    for (n, at) in at.into_iter().enumerate() {
        strike(&mut samples, at, 5000.0, 0.25, 0.03, seed * 1000 + n as u64);
    }
    samples
}

/// Two shakers, the second only in the second half, where they're struck
/// together once: every stroke of both found, that one once.
#[test]
fn every_track_of_one_instrument_is_heard() {
    let every = |from: f64| (0..8).map(move |n| from + f64::from(n) * 0.25);
    let first = shaken(10.0, 1, every(1.0));
    let second = shaken(9.0, 2, every(5.0).chain([1.0 + 0.004]));
    let (song, notes) = heard_percussion(vec![(2, "Shaker", first), (3, "Shaker 2", second)], editing::DetectPatch::default());
    let mut at: Vec<f64> = group(&song).events.iter().map(|e| e.at).collect();
    at.sort_by(f64::total_cmp);
    let expected: Vec<f64> = every(1.0).chain(every(5.0)).collect();
    assert_eq!(at.len(), expected.len(), "{at:?}");
    assert!(at.iter().zip(&expected).all(|(at, line)| (at - line).abs() < 0.006), "{at:?}");
    assert!(notes.iter().any(|note| note.starts_with("recorded apart")), "{notes:?}");
}

/// A shake back and forth, 45 ms from one to the other: two strokes, or
/// one when told that nothing is struck again so soon.
#[test]
fn strokes_sooner_than_the_set_retrigger_are_one() {
    let shaker = || {
        shaken(
            10.0,
            3,
            (0..12).flat_map(|n| [1.0 + f64::from(n) * 0.5, 1.045 + f64::from(n) * 0.5]),
        )
    };
    let count = |retrig_ms| {
        let settings = editing::DetectPatch {
            retrig_ms,
            ..editing::DetectPatch::default()
        };
        group(&heard_percussion(vec![(2, "Shaker", shaker())], settings).0).events.len()
    };
    assert_eq!((count(None), count(Some(80.0))), (24, 12));
}

/// A groove taken from a shaker has its soft strokes, not its accents only.
#[test]
fn a_shakers_groove_has_its_soft_strokes() {
    let mut shaker = silence(10.0, 4);
    for n in 0..64_u32 {
        let loud = if n % 4 == 0 { 0.25 } else { 0.06 };
        strike(&mut shaker, 1.0 + f64::from(n) * 0.125, 5000.0, loud, 0.06, 50 + u64::from(n));
    }
    let song = Song {
        tracks: Tracks::from_tracks([Track::new(TrackId(2), "Shaker")]),
        items: Items::from_items([audio_item(1, 2, "shaker.wav", 10.0)]),
        ..Song::default()
    };
    let media = Memory::with([("shaker.wav", shaker)]);
    let times = crate::lines::plays(&media, &song, TrackId(2)).expect("heard");
    assert_eq!(times.len(), 64, "{times:?}");
}

/// A kit's own folder set up with percussion and a second kit inside it:
/// they are left out, and said.
#[test]
fn a_kit_is_set_up_without_the_percussion_and_the_other_kit_in_its_folder() {
    let track = |id, name: &str, parent: Option<u64>| Track {
        parent: parent.map(TrackId),
        ..Track::new(TrackId(id), name)
    };
    let tracks = [
        track(1, "Drums", None),
        track(2, "Drum Kit", Some(1)),
        track(3, "Kick", Some(2)),
        track(4, "Snare", Some(2)),
        track(5, "Rooms", Some(1)),
        track(6, "Electronic Kit", Some(1)),
        track(7, "Kick 808", Some(6)),
        track(8, "Percussion", Some(1)),
        track(9, "Shaker", Some(8)),
    ];
    let song = Song {
        tracks: Tracks::from_tracks(tracks),
        items: Items::from_items([3, 4, 5, 7, 9].map(|id| audio_item(id, id, "a.wav", 10.0))),
        ..Song::default()
    };
    let engine = EditingEngine::new(Memory::with([]));
    let (after, outcome, _) = run(
        &engine,
        &song,
        EditRequest::SetUpKit {
            group: GROUP,
            folder: None,
        },
    );
    let mics: Vec<u64> = group(&after).tracks.iter().map(|t| t.track.0).collect();
    assert_eq!(mics, [3, 4, 5]);
    let left = outcome.report.notes.iter().find(|note| note.starts_with("left out")).expect("said");
    assert!(left.contains("Kick 808, Shaker"), "{left}");
}

#[test]
fn a_section_has_its_first_hit_played_early_and_not_the_next_ones() {
    let strokes = [
        ("Kick", at(0, 0.0) - 0.012),
        ("Snare", at(0, 1.0) + 0.008),
        ("Kick", at(2, 0.0) - 0.012),
    ];
    let (song, engine) = played(&strokes, Some(("Verse", 2)));
    let verse = match to(Target::Grid) {
        EditRequest::QuantizeEvents {
            group,
            settings,
            lock,
            plan,
            ..
        } => EditRequest::QuantizeEvents {
            group,
            place: Where {
                sections: vec!["Verse".into()],
                ..Where::everywhere()
            },
            settings,
            lock,
            plan,
        },
        _ => unreachable!(),
    };
    let (song, ..) = run(&engine, &song, verse);
    assert!(
        (now(&song, strokes[0].1) - at(0, 0.0)).abs() < 1e-3,
        "its downbeat goes on the line"
    );
    assert!((now(&song, strokes[2].1) - strokes[2].1).abs() < 1e-6, "the next section's stays");
}

#[test]
fn a_run_locked_through_an_odd_bar_goes_on_from_the_next_bar_s_start() {
    // The bar at 10.05 s starts off the sixteenths before it.
    let run_from = |start: f64| (0..8).map(move |n| start + f64::from(n) * 0.125);
    let lines: Vec<f64> = run_from(9.0).chain(run_from(10.05)).collect();
    let strokes: Vec<(&str, f64)> = lines.iter().map(|line| ("Kick", line + 0.006)).collect();
    let (mut song, engine) = played(&strokes, None);
    let common = tempo_map::TimeSignature {
        numerator: 4,
        denominator: 4,
    };
    let change = tempo_map::TempoPoint {
        at: 10.05,
        bpm: 120.0,
        signature: Some(common),
        shape: tempo_map::TempoShape::default(),
        tension: 0.0,
    };
    song.tempo = tempo_map::TempoMap::from_points(120.0, common, vec![change]);
    let mut locked = to(Target::Grid);
    if let EditRequest::QuantizeEvents { lock, .. } = &mut locked {
        *lock = Some(ClassLabel::new("Kick"));
    }
    let (song, ..) = run(&engine, &song, locked);
    for line in lines {
        assert!(
            (now(&song, line + 0.006) - line).abs() < 1e-3,
            "{line} s: {}",
            now(&song, line + 0.006)
        );
    }
}
