//! The editing contract's promises, as tests any [`Editor`] runs. Every
//! implementation, fakes included, runs them with one line:
//!
//! ```ignore
//! editing_conformance::suite!(EditingEngine::new); // -> impl Editor
//! ```
//!
//! They hold whatever the editor hears: what the document refuses is
//! refused the same way; what the document says is read back as it is;
//! whatever an edit comes to applies to the document it was worked out
//! from, touches only its group's tracks, and is the same every time.

use std::collections::BTreeSet;

use editing::{
    ClassLabel, EditAnswer, EditGroup, EditGroupId, EditOutcome, EditQuery, EditRequest, Editing, EditingAction, EditingError, Editor,
    Event, EventId, GroupTrack, Origin, Preset, RequestError, Scope, Shift, Song, Span, Where, Zone, ZoneId, ZoneKind, ZoneOrigin,
    request::{BenchFrom, EventFilter},
};
use item::{Item, ItemId, Items, KindData, KindValue};
use track::{Track, TrackId, Tracks};

/// The group every promise edits.
pub const GROUP: EditGroupId = EditGroupId(1);

/// What the promises are run on and checked with.
mod support {
    use super::*;

    /// A small song: three tracks cut as one (two sources of a class each,
    /// one cut with them), a few events, a fill and a protect zone, and an
    /// item of recording on each track. No lanes set up yet.
    #[must_use]
    pub(crate) fn song() -> Song {
        let (a, b) = (ClassLabel::new("A"), ClassLabel::new("B"));
        let mut group = EditGroup::new(GROUP, "Group", Preset::plain());
        group.tracks = vec![
            GroupTrack::new(TrackId(1), [a.clone()]),
            GroupTrack::new(TrackId(2), [b.clone()]),
            GroupTrack::new(TrackId(3), []),
        ];
        let event = |id: &str, class: &ClassLabel, at: f64| {
            let mut e = Event::new(EventId::new(id), class.clone(), at);
            e.peak_db = -6.0;
            e
        };
        group.events = vec![
            event("a1", &a, 0.5),
            event("b1", &b, 1.0),
            event("a2", &a, 1.5),
            event("b2", &b, 2.0),
        ];
        group.zones = vec![
            Zone {
                id: ZoneId(1),
                start: 1.9,
                end: 2.1,
                kind: ZoneKind::Fill,
                origin: ZoneOrigin::Approved,
                note: String::new(),
                grid: None,
            },
            Zone {
                id: ZoneId(2),
                start: 0.4,
                end: 0.6,
                kind: ZoneKind::Protect,
                origin: ZoneOrigin::Manual,
                note: String::new(),
                grid: None,
            },
        ];
        let editing = Editing::default()
            .apply(&EditingAction::AddEditGroup { group })
            .expect("the conformance song's group is a group");
        let items = (1..=3).map(|t| {
            let mut item = Item::new(ItemId(t), TrackId(t), "audio", 0.0, 3.0);
            item.data = KindData::from([("source".to_string(), KindValue::Text(format!("track{t}.wav")))]);
            item
        });
        Song {
            editing,
            tracks: Tracks::from_tracks((1..=3).map(|t| Track::new(TrackId(t), format!("Track {t}")))),
            items: Items::from_items(items),
            ..Song::default()
        }
    }

    /// An outcome's editing actions applied in order to `editing`.
    ///
    /// # Panics
    ///
    /// One is refused.
    #[must_use]
    pub(crate) fn apply(editing: &Editing, outcome: &EditOutcome) -> Editing {
        outcome.editing.iter().fold(editing.clone(), |state, action| {
            state.apply(action).unwrap_or_else(|why| panic!("{action:?} was refused: {why}"))
        })
    }

    /// That `outcome` applies to `song` and stays on its group's tracks.
    ///
    /// # Panics
    ///
    /// It doesn't.
    pub(crate) fn holds_to(song: &Song, outcome: &EditOutcome) {
        let _ = apply(&song.editing, outcome);
        let tracks: BTreeSet<TrackId> = song
            .editing
            .groups()
            .iter()
            .flat_map(|g| g.tracks.iter().map(|t| t.track))
            .collect();
        let mut items = song.items.clone();
        for action in &outcome.items {
            items = items.apply(action).unwrap_or_else(|why| panic!("{action:?} was refused: {why}"));
        }
        for item in items.all().iter().filter(|i| song.items.get(i.id) != Some(*i)) {
            assert!(tracks.contains(&item.track), "{item:?} is on a track of no group");
        }
        for (track, _) in &outcome.comping {
            assert!(tracks.contains(track), "comping on track {} of no group", track.0);
        }
    }
}

use support::{apply, holds_to, song};

fn ids(n: &[&str]) -> Vec<EventId> {
    n.iter().map(|id| EventId::new(*id)).collect()
}

/// Requests the document refuses: each refused by the editor exactly as
/// [`EditRequest::check`] refuses it, before anything is heard.
pub fn what_the_document_refuses_is_refused<E: Editor>(new: impl Fn() -> E) {
    let editor = new();
    let song = song();
    let refused = [
        EditRequest::RenewIds { group: EditGroupId(9) },
        EditRequest::Delete {
            group: GROUP,
            ids: Vec::new(),
        },
        EditRequest::Delete {
            group: GROUP,
            ids: ids(&["nowhere"]),
        },
        EditRequest::Revert {
            group: GROUP,
            place: Where::everywhere(),
            hold: false,
            keep_manual: false,
        },
        EditRequest::Bench {
            group: GROUP,
            from: BenchFrom::Events,
            list: None,
            repeat: 0,
            keep: false,
        },
        // A cut before the group's lanes are set up.
        EditRequest::Place {
            group: GROUP,
            ids: ids(&["a1"]),
            to: Shift::By { ms: 5.0 },
            snap: false,
        },
    ];
    for request in refused {
        let expected = request.check(&song.editing).expect_err("each of these is refused by the document");
        assert_eq!(editor.edit(song.clone(), request.clone()), Err(expected), "{request:?}");
    }
    let query = EditQuery::Settings { group: EditGroupId(9) };
    assert_eq!(
        editor.read(song.clone(), query),
        Err(RequestError::Editing(EditingError::NoSuchGroup { id: EditGroupId(9) }))
    );
    let explain = EditQuery::Explain {
        group: GROUP,
        id: Some(EventId::new("nowhere")),
        at: None,
        class: None,
        window_ms: None,
        points: None,
    };
    assert_eq!(editor.read(song, explain.clone()), Err(explain.check(&song_editing()).unwrap_err()));
}

/// An outcome with its timings cleared: they're the machine's, not the edit's.
fn untimed(mut outcome: EditOutcome) -> EditOutcome {
    outcome.report.took_ms.clear();
    outcome
}

fn song_editing() -> Editing {
    song().editing
}

/// What the document holds is read back as it is.
pub fn the_documents_values_are_read_back<E: Editor>(new: impl Fn() -> E) {
    let editor = new();
    let song = song();
    let group = song.editing.group(GROUP).expect("the song's group").clone();
    let read = |query: EditQuery| editor.read(song.clone(), query).expect("a read of the song's group");
    assert_eq!(
        read(EditQuery::Settings { group: GROUP }),
        EditAnswer::Settings(group.settings.clone())
    );
    assert_eq!(
        read(EditQuery::DetectSettings { group: GROUP }),
        EditAnswer::DetectSettings(group.detect)
    );
    let EditAnswer::Zones(zones) = read(EditQuery::Zones { group: GROUP }) else {
        panic!("zones")
    };
    assert_eq!(zones.iter().map(|z| z.id.0).collect::<Vec<_>>(), [2, 1], "protect zones first");
    let EditAnswer::Events(rows) = read(EditQuery::Events {
        group: GROUP,
        filter: EventFilter {
            classes: vec![ClassLabel::new("A")],
            ..EventFilter::default()
        },
    }) else {
        panic!("events")
    };
    assert_eq!(rows.iter().map(|r| r.event.id.0.as_str()).collect::<Vec<_>>(), ["a1", "a2"]);
    assert!(
        rows.iter().all(|r| r.plays == Some(r.event.at)),
        "before any edit, each plays where it was recorded"
    );
    let EditAnswer::ChangeList(list) = read(EditQuery::ChangeList { group: GROUP }) else {
        panic!("change list")
    };
    assert_eq!(list.events.len(), group.events.len());
    assert!(editing::request::LIST_FORMATS.contains(&list.format.as_str()));
    let EditAnswer::Bars(bars) = read(EditQuery::Bars {
        group: GROUP,
        from_bar: 1,
        to_bar: Some(500),
    }) else {
        panic!("bars")
    };
    assert_eq!(bars.len(), editing::service::MOST_BARS as usize, "at most 64 bars");
    let counts: Vec<u32> = bars.iter().take(2).map(|bar| bar.events.values().sum()).collect();
    assert_eq!(counts, [3, 1], "a bar is 2 s at 120 in 4/4: the event at 2 s is in bar 2");
    let scope = Scope {
        tracks: vec![TrackId(2)],
        spans: vec![Span { from: 0.0, to: 1.0 }],
    };
    let EditAnswer::Scope(answer) = read(EditQuery::Scope { scope }) else {
        panic!("scope")
    };
    assert_eq!((answer.group, answer.tracks), (GROUP, vec![TrackId(1), TrackId(2), TrackId(3)]));
}

/// Whatever an edit comes to applies, action by action, to the document
/// it was worked out from, and its items are on the group's tracks only.
pub fn an_outcome_applies_to_its_document<E: Editor>(new: impl Fn() -> E) {
    let editor = new();
    let song = song();
    let requests = [
        EditRequest::AddSnappedEvent {
            group: GROUP,
            class: ClassLabel::new("A"),
            at: 2.5,
            now: false,
            snap: false,
            note: "by hand".into(),
        },
        EditRequest::RenewIds { group: GROUP },
        EditRequest::MarkKinds { group: GROUP },
        EditRequest::SetStrength {
            group: GROUP,
            ids: Vec::new(),
            place: editing::Where::default(),
            classes: Vec::new(),
            change: editing::StrengthChange::Even { percent: 50.0 },
        },
        EditRequest::LockInPlace {
            group: GROUP,
            locked: true,
        },
        EditRequest::PutBack {
            group: GROUP,
            span: None,
            by_ms: None,
        },
    ];
    for request in requests {
        let outcome = editor
            .edit(song.clone(), request.clone())
            .expect("an edit the document alone decides");
        holds_to(&song, &outcome);
        let again = editor.edit(song.clone(), request).expect("the same edit again");
        assert_eq!(
            untimed(again),
            untimed(outcome),
            "the same song and request, the same outcome (its timings aside)"
        );
    }
    let added = editor
        .edit(
            song.clone(),
            EditRequest::AddSnappedEvent {
                group: GROUP,
                class: ClassLabel::new("A"),
                at: 2.5,
                now: false,
                snap: false,
                note: String::new(),
            },
        )
        .expect("placed by hand");
    let after = apply(&song.editing, &added);
    let placed = after
        .group(GROUP)
        .expect("group")
        .events
        .iter()
        .find(|e| (e.at - 2.5).abs() < 1e-9)
        .expect("the new event");
    assert_eq!(placed.origin, Origin::Manual, "an event placed by hand is the hand's");
}

/// Each promise is a test in the crate that calls this.
#[macro_export]
macro_rules! suite {
    ($new:expr) => {
        /// The editing contract's promises (`editing-conformance`), one test each.
        #[allow(unused_imports)]
        mod conformance {
            use super::*;

            #[test]
            fn what_the_document_refuses_is_refused() {
                $crate::what_the_document_refuses_is_refused($new);
            }

            #[test]
            fn the_documents_values_are_read_back() {
                $crate::the_documents_values_are_read_back($new);
            }

            #[test]
            fn an_outcome_applies_to_its_document() {
                $crate::an_outcome_applies_to_its_document($new);
            }
        }
    };
}
