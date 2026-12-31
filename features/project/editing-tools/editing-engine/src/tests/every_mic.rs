//! Edits that listen, on a kit: every mic is heard, whichever was named.

use editing::{ClassLabel, EditGroup, EditGroupId, EditingAction, Event, EventId, GroupTrack, Preset};
use item::{Item, ItemAction, ItemId, KindData, KindValue};
use item_editing::{ArrangeRequest, Measure, On, Outcome, Treat, gain_of};
use project::{ProjectAction, ProjectState};
use track::{Track, TrackAction, TrackId};

use super::support::{Memory, silence, strike};
use crate::EditingEngine;

const KICK: TrackId = TrackId(1);
const SNARE: TrackId = TrackId(2);
/// Nobody hits it: its hiss alone.
const TOM: TrackId = TrackId(3);
/// Where each is struck, seconds, in 8 s of song.
const KICKS: [f64; 2] = [1.0, 6.0];
const SNARES: [f64; 2] = [3.0, 6.0];

/// A kick mic and a snare mic that starts a little later, each with its own
/// drum alone, and a tom's that hears nothing.
fn kit() -> (ProjectState, EditingEngine) {
    kit_with(|_| {})
}

/// [`kit`], something more on the kick's mic.
fn kit_with(more: impl Fn(&mut [f32])) -> (ProjectState, EditingEngine) {
    let struck = |at: [f64; 2], hz, seed| {
        let mut heard = silence(8.0, seed);
        for (n, at) in at.into_iter().enumerate() {
            strike(&mut heard, at, hz, 0.7, 0.3, seed + n as u64);
        }
        heard
    };
    let mut kick = struck(KICKS, 60.0, 3);
    more(&mut kick);
    let hiss = silence(8.0, 17).into_iter().map(|x| x * 5.0).collect();
    let media = Memory::with([("kick.wav", kick), ("snare.wav", struck(SNARES, 200.0, 9)), ("tom.wav", hiss)]);
    let mic = |id: u64, name: &str, from: f64| Item {
        offset: from,
        data: KindData::from([("source".to_string(), KindValue::Text(name.to_string()))]),
        ..Item::new(ItemId(id), TrackId(id), "audio", from, 8.0 - from)
    };
    let mut group = EditGroup::new(EditGroupId(1), "Drums", Preset::default());
    group.tracks = [(KICK, "Kick"), (SNARE, "Snare"), (TOM, "Tom")]
        .map(|(track, class)| GroupTrack::new(track, [ClassLabel::new(class)]))
        .to_vec();
    let actions: Vec<ProjectAction> = vec![
        TrackAction::AddTrack {
            track: Track::new(KICK, "Kick"),
        }
        .into(),
        TrackAction::AddTrack {
            track: Track::new(SNARE, "Snare"),
        }
        .into(),
        TrackAction::AddTrack {
            track: Track::new(TOM, "Tom"),
        }
        .into(),
        ItemAction::AddItem {
            item: mic(1, "kick.wav", 0.0),
        }
        .into(),
        ItemAction::AddItem {
            item: mic(2, "snare.wav", 0.1),
        }
        .into(),
        ItemAction::AddItem {
            item: mic(3, "tom.wav", 0.0),
        }
        .into(),
        EditingAction::AddEditGroup { group }.into(),
    ];
    (ProjectState::default().apply_all(&actions).unwrap(), EditingEngine::new(media))
}

/// The kick's track named, the snare's mic only going along.
fn on_the_kick() -> On {
    On {
        tracks: vec![KICK],
        ..On::default()
    }
}

/// Each mic's pieces after it, as start and end.
fn pieces(song: &ProjectState, outcome: &Outcome) -> [Vec<(f64, f64)>; 2] {
    let actions: Vec<ProjectAction> = outcome.items.iter().cloned().map(Into::into).collect();
    let after = song.apply_all(&actions).unwrap();
    [KICK, SNARE].map(|track| {
        let mut all: Vec<(f64, f64)> = after.items.on(track).map(|item| (item.position, item.end())).collect();
        all.sort_by(|a, b| a.0.total_cmp(&b.0));
        all
    })
}

#[test]
fn silence_on_one_mic_is_no_silence_while_another_plays() {
    let (song, engine) = kit();
    // A level said, and each mic's own: the tom's hiss is no sound to it.
    for threshold_db in [Some(-40.0), None] {
        let strip = ArrangeRequest::StripSilence {
            on: on_the_kick(),
            threshold_db,
            least_silence: 0.25,
            before: 0.03,
            after: 0.08,
            fade: 0.005,
        };
        let [kick, snare] = pieces(&song, &engine.arrange(&song, &strip).unwrap());
        assert_eq!(kick.len(), 3, "round 1, 3 and 6 s at {threshold_db:?}: {kick:?}");
        assert_eq!(kick, snare, "cut alike, though one starts later");
        for at in [1.0, 3.0, 6.0] {
            assert!(
                kick.iter().any(|(from, to)| *from < at && *to > at + 0.05),
                "{at} is kept: {kick:?}"
            );
        }
    }
}

#[test]
fn a_kit_is_split_at_what_any_mic_hears_once() {
    let (song, engine) = kit();
    let split = ArrangeRequest::SplitAtAttacks {
        on: on_the_kick(),
        sensitivity: 0.5,
    };
    let [kick, snare] = pieces(&song, &engine.arrange(&song, &split).unwrap());
    assert_eq!(kick.len(), 4, "at 1, 3 and once at 6 s: {kick:?}");
    for ((start, _), at) in kick.iter().skip(1).zip([1.0, 3.0, 6.0]) {
        assert!((at - start) < 0.01 && *start <= at, "{start} is just before {at}");
    }
    let starts = |pieces: &[(f64, f64)]| pieces.iter().skip(1).map(|piece| piece.0).collect::<Vec<_>>();
    assert_eq!(starts(&kick), starts(&snare));
}

/// A tick of 3 ms on the kick's mic at `at`.
fn tick(into: &mut [f32], at: f64) {
    let rate = f64::from(super::support::RATE);
    for n in 0..(0.003 * rate) as usize {
        into[(at * rate) as usize + n] += 0.03 * (n as f64 / rate * 9_000.0).sin() as f32;
    }
}

#[test]
fn nothing_is_cleaned_from_under_another_mics_stroke() {
    // One tick while the snare rings, one while nobody plays.
    let (song, engine) = kit_with(|kick| [3.06, 4.5].into_iter().for_each(|at| tick(kick, at)));
    let clean = ArrangeRequest::CleanUp {
        on: on_the_kick(),
        breaths: Treat::Keep,
        clicks: Treat::Cut,
        noise: Treat::Keep,
        sensitivity: 1.0,
        leave: Vec::new(),
    };
    let ticks = |song: &ProjectState| -> Vec<i64> {
        let spots = engine.arrange(song, &clean).unwrap().report.spots;
        let clicks = spots.iter().filter(|spot| spot.what == "click");
        clicks.map(|spot| (spot.start * 10.0).round() as i64).collect()
    };
    let group = EditingAction::RemoveEditGroup { id: EditGroupId(1) };
    let alone = song.apply(&group.into()).unwrap();
    assert_eq!(ticks(&alone), [31, 45], "both are there, on a mic by itself");
    assert_eq!(ticks(&song), [45]);
}

#[test]
fn a_hits_ring_is_turned_up_as_much_as_the_hit_not_to_its_level() {
    let (mut song, engine) = kit();
    // The kick at 1 s and the snare at 3 s, each cut from its ring, as a
    // quantize that draws one out leaves them.
    let mut actions: Vec<ProjectAction> = [("Kick", 1.0), ("Snare", 3.0)]
        .map(|(class, at)| {
            let event = Event::new(EventId::new(class), ClassLabel::new(class), at);
            EditingAction::AddEvent { id: EditGroupId(1), event }.into()
        })
        .to_vec();
    for track in 1..=3 {
        let mut piece = track;
        for (n, at) in [0.99, 1.1, 2.99, 3.1].into_iter().enumerate() {
            let (id, new_id) = (ItemId(piece), ItemId(track * 100 + n as u64));
            actions.push(ItemAction::SplitItem { id, at, new_id }.into());
            piece = new_id.0;
        }
    }
    song = song.apply_all(&actions).unwrap();
    let level = ArrangeRequest::NormalizeItems {
        on: on_the_kick(),
        db: -3.0,
        by: Measure::Peak,
        together: false,
    };
    let turned = engine.arrange(&song, &level).unwrap();
    let actions: Vec<ProjectAction> = turned.items.into_iter().map(Into::into).collect();
    let after = song.apply_all(&actions).unwrap();
    let gain = |id: u64| gain_of(after.items.get(ItemId(id)).unwrap());
    for mic in [100, 200] {
        let [kick, its_ring, snare, its_ring_too] = [mic, mic + 1, mic + 2, mic + 3].map(gain);
        assert!(kick > 1.0 && snare > 1.0, "{kick} {snare}");
        assert_eq!((its_ring, its_ring_too), (kick, snare));
    }
}

#[test]
fn prepared_edits_match_the_original_mics_even_after_reopening() {
    let (song, engine) = kit_with(|kick| tick(kick, 4.5));
    let folder = tempfile::tempdir().unwrap();
    for name in ["kick.wav", "snare.wav", "tom.wav"] {
        std::fs::write(folder.path().join(name), name).unwrap();
    }
    let root = std::sync::Arc::new(std::sync::Mutex::new(folder.path().display().to_string()));
    let prep = crate::Preparation::new(engine.media.clone(), super::support::RATE, root.clone());
    for item in song.items.all().iter() {
        prep.prepare(item, &song.tempo, &|| true);
    }
    let count = std::fs::read_dir(folder.path().join("Peaks"))
        .unwrap()
        .flatten()
        .filter(|f| f.path().extension().is_some_and(|x| x == "analysis"))
        .count();
    assert_eq!(count, 3);
    // No audio is available from the second reader. Even the choice of
    // which microphones heard a stroke must come back from disk.
    let empty = Memory::with([]);
    let second = crate::Preparation::new(empty.clone(), super::support::RATE, root);
    let prepared = EditingEngine::new(empty).with_preparation(second);
    for request in [
        ArrangeRequest::Tighten {
            on: on_the_kick(),
            to: item_editing::Against::Grid(4),
            method: item_editing::Method::Slice,
            strength: 1.,
            window: None,
            sensitivity: 0.5,
            leave: vec![],
        },
        ArrangeRequest::SplitAtAttacks {
            on: on_the_kick(),
            sensitivity: 0.5,
        },
        ArrangeRequest::NormalizeItems {
            on: on_the_kick(),
            by: Measure::Peak,
            db: -3.,
            together: false,
        },
        ArrangeRequest::NormalizeItems {
            on: on_the_kick(),
            by: Measure::Average,
            db: -6.,
            together: true,
        },
        ArrangeRequest::StripSilence {
            on: on_the_kick(),
            threshold_db: Some(-26.),
            least_silence: 0.15,
            before: 0.05,
            after: 0.11,
            fade: 0.005,
        },
        ArrangeRequest::CleanUp {
            on: on_the_kick(),
            breaths: Treat::Keep,
            clicks: Treat::Cut,
            noise: Treat::Cut,
            sensitivity: 0.5,
            leave: Vec::new(),
        },
    ] {
        assert_eq!(prepared.arrange(&song, &request), engine.arrange(&song, &request), "{request:?}");
    }
    let item = song.items.get(ItemId(1)).unwrap();
    assert!(prepared.measured(item).is_some());
    let mut trimmed = item.clone();
    trimmed.offset += 0.01;
    assert!(prepared.measured(&trimmed).is_none());
    std::fs::write(folder.path().join("kick.wav"), b"new recording").unwrap();
    assert!(prepared.measured(item).is_none());
}

#[test]
fn cold_edit_reads_the_mics_without_publishing_unverified_measurements() {
    let (song, engine) = kit();
    let folder = tempfile::tempdir().unwrap();
    for name in ["kick.wav", "snare.wav", "tom.wav"] {
        std::fs::write(folder.path().join(name), name).unwrap();
    }
    let root = std::sync::Arc::new(std::sync::Mutex::new(folder.path().display().to_string()));
    let prep = crate::Preparation::new(engine.media.clone(), super::support::RATE, root);
    let cold = engine.clone().with_preparation(prep);
    let request = ArrangeRequest::SplitAtAttacks {
        on: on_the_kick(),
        sensitivity: 0.5,
    };
    let expected = engine.arrange(&song, &request).unwrap();
    assert_eq!(cold.arrange(&song, &request).unwrap(), expected);
    assert!(!folder.path().join("Peaks").exists());
}

#[test]
fn integrated_loudness_keeps_opposite_stereo_channels_separate() {
    let left: Vec<f32> = (0..48_000).map(|n| (n as f32 * std::f32::consts::TAU / 48.).sin() * 0.25).collect();
    let right = left.iter().map(|sample| -sample).collect();
    let media = Memory::with_channels([("tone.wav", vec![left.clone(), right])]);
    let engine = EditingEngine::new(media);
    let id = ItemId(1);
    let item = audio_item::AudioItem::new("tone.wav").item(id, KICK, 0., 1.);
    let project = ProjectState::from_parts([Track::new(KICK, "Tone")], [item]);
    let request = ArrangeRequest::NormalizeItems {
        on: on_the_kick(),
        db: -18.,
        by: Measure::Lufs,
        together: false,
    };
    let changes = engine.arrange(&project, &request).unwrap();
    let actions: Vec<ProjectAction> = changes.items.into_iter().map(Into::into).collect();
    let after = project.apply_all(&actions).unwrap();
    let gain = gain_of(after.items.get(id).unwrap());
    // A stereo 1 kHz sine at quarter scale measures about -12 LUFS.
    assert!((20.0 * gain.log10() + 6.).abs() < 0.2, "{gain}");
}

#[test]
fn an_items_levels_are_as_recorded_whatever_its_gain() {
    // Samples either side of each crest: the true peak is between them.
    let tone: Vec<f32> = (0..96_000)
        .map(|n| ((n as f32 + 0.5) * std::f32::consts::TAU / 4.0).sin() * 0.5)
        .collect();
    let engine = EditingEngine::new(Memory::with_channels([("tone.wav", vec![tone.clone(), tone])]));
    let id = ItemId(1);
    let quiet = audio_item::AudioItem {
        gain: 0.1,
        ..audio_item::AudioItem::new("tone.wav")
    };
    let project = ProjectState::from_parts([Track::new(KICK, "Tone")], [quiet.item(id, KICK, 0., 2.)]);
    let said = engine
        .arrange_read(&project, &item_editing::ArrangeQuery::ItemLevels { item: id })
        .unwrap();
    let levels: item_editing::Levels = serde_json::from_value(said).unwrap();
    let peak = levels.true_peak_db.expect("it sounds");
    assert!((peak + 6.02).abs() < 0.5, "between the samples, at -9: {peak}");
    assert!((levels.most_gain().unwrap() - (-1.0 - peak)).abs() < 1e-9);
    assert!(levels.lufs.is_some());
    assert_eq!((levels.rate, levels.channels, levels.seconds), (48_000, 2, 2.0));
    assert!(
        engine
            .arrange_read(&project, &item_editing::ArrangeQuery::ItemLevels { item: ItemId(9) })
            .is_err()
    );
}
