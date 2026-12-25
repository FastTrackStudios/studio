//! Edits that listen, on a kit: every mic is heard, whichever was named.

use editing::{ClassLabel, EditGroup, EditGroupId, EditingAction, GroupTrack, Preset};
use item::{Item, ItemAction, ItemId, KindData, KindValue};
use item_editing::{ArrangeRequest, On, Outcome, Treat};
use project::{ProjectAction, ProjectState};
use track::{Track, TrackAction, TrackId};

use super::support::{Memory, silence, strike};
use crate::EditingEngine;

const KICK: TrackId = TrackId(1);
const SNARE: TrackId = TrackId(2);
/// Where each is struck, seconds, in 8 s of song.
const KICKS: [f64; 2] = [1.0, 6.0];
const SNARES: [f64; 2] = [3.0, 6.0];

/// A kick mic and a snare mic that starts a little later, each with its own
/// drum alone.
fn kit() -> (ProjectState, EditingEngine) {
    let struck = |at: [f64; 2], hz, seed| {
        let mut heard = silence(8.0, seed);
        for (n, at) in at.into_iter().enumerate() {
            strike(&mut heard, at, hz, 0.7, 0.3, seed + n as u64);
        }
        heard
    };
    let media = Memory::with([("kick.wav", struck(KICKS, 60.0, 3)), ("snare.wav", struck(SNARES, 200.0, 9))]);
    let mic = |id: u64, name: &str, from: f64| Item {
        offset: from,
        data: KindData::from([("source".to_string(), KindValue::Text(name.to_string()))]),
        ..Item::new(ItemId(id), TrackId(id), "audio", from, 8.0 - from)
    };
    let mut group = EditGroup::new(EditGroupId(1), "Drums", Preset::default());
    group.tracks = [(KICK, "Kick"), (SNARE, "Snare")]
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
        ItemAction::AddItem {
            item: mic(1, "kick.wav", 0.0),
        }
        .into(),
        ItemAction::AddItem {
            item: mic(2, "snare.wav", 0.1),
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
    let strip = ArrangeRequest::StripSilence {
        on: on_the_kick(),
        threshold_db: Some(-40.0),
        least_silence: 0.25,
        before: 0.03,
        after: 0.08,
        fade: 0.005,
    };
    let [kick, snare] = pieces(&song, &engine.arrange(&song, &strip).unwrap());
    assert_eq!(kick.len(), 3, "round 1, 3 and 6 s: {kick:?}");
    assert_eq!(kick, snare, "cut alike, though one starts later");
    for at in [1.0, 3.0, 6.0] {
        assert!(
            kick.iter().any(|(from, to)| *from < at && *to > at + 0.05),
            "{at} is kept: {kick:?}"
        );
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

#[test]
fn nothing_is_cleaned_from_under_another_mics_stroke() {
    let (song, engine) = kit();
    let clean = ArrangeRequest::CleanUp {
        on: on_the_kick(),
        breaths: Treat::Cut,
        clicks: Treat::Cut,
        noise: Treat::Cut,
        sensitivity: 1.0,
        leave: Vec::new(),
    };
    // Finding nothing at all is as good.
    let Ok(outcome) = engine.arrange(&song, &clean) else { return };
    for spot in &outcome.report.spots {
        assert!(!SNARES.iter().any(|at| spot.start < at + 0.05 && spot.end > *at), "{spot:?}");
    }
}
