//! Filling gaps through the engine: the recording's own stops stay, on the
//! mic that has them, and what can't be cut is refused.

use editing::{
    ClassLabel, EditGroup, EditGroupId, EditLanes, EditRequest, Editing, EditingAction, Editor, GroupTrack, Preset, RequestError, Song,
    Where,
};
use item::{Item, ItemId, Items, KindData, KindValue, StretchMarker};
use track::{Track, TrackId, Tracks};

use super::support::{Memory, RATE};
use crate::{EditingEngine, audio};
use comping::LaneId;

const GROUP: EditGroupId = EditGroupId(1);
const LANES: EditLanes = EditLanes {
    source: LaneId(1),
    edit: LaneId(2),
};

fn slice(id: u64, track: u64, lane: LaneId, (at, length, offset): (f64, f64, f64)) -> Item {
    Item {
        lane: Some(lane),
        offset,
        data: KindData::from([("source".to_string(), KindValue::Text(format!("{track}.wav")))]),
        ..Item::new(ItemId(id), TrackId(track), "audio", at, length)
    }
}

/// A kick heard throughout but for a stop from 8 to 20 s, with 50 ms cut
/// out at 5 s; and a tom with nothing between its strokes.
fn song() -> Song {
    let mut kit = EditGroup::new(GROUP, "Drums", Preset::default());
    kit.tracks = [(1, "Kick"), (2, "Tom")]
        .map(|(id, class)| GroupTrack {
            lanes: Some(LANES),
            ..GroupTrack::new(TrackId(id), [ClassLabel::new(class)])
        })
        .to_vec();
    let kick = [(0.0, 8.0, 0.0), (20.0, 8.0, 20.0)];
    let cut = [(0.0, 5.0, 0.0), (5.05, 2.95, 5.05), (20.01, 7.99, 20.0)];
    let tom = [(1.0, 0.5, 1.0), (7.0, 0.5, 7.0), (24.0, 0.5, 24.0)];
    let on = |track, lane, first: u64, places: &[(f64, f64, f64)]| -> Vec<Item> {
        places
            .iter()
            .zip(first..)
            .map(|(place, id)| slice(id, track, lane, *place))
            .collect()
    };
    let items = [
        on(1, LANES.source, 1, &kick),
        on(1, LANES.edit, 11, &cut),
        on(2, LANES.source, 21, &tom),
        on(2, LANES.edit, 31, &tom),
    ];
    Song {
        editing: Editing::default().apply(&EditingAction::AddEditGroup { group: kit }).unwrap(),
        tracks: Tracks::from_tracks([Track::new(TrackId(1), "Kick In"), Track::new(TrackId(2), "Tom")]),
        items: Items::from_items(items.concat()),
        ..Song::default()
    }
}

fn fill() -> EditRequest {
    EditRequest::FillGaps {
        group: GROUP,
        place: Where::everywhere(),
    }
}

#[test]
fn only_the_edit_s_own_gaps_are_filled_each_on_its_mic() {
    let song = song();
    let outcome = EditingEngine::new(Memory::with([])).edit(song.clone(), fill()).unwrap();
    assert_eq!(outcome.report.notes, ["1 gaps filled"]);
    let after = song.after(&outcome).unwrap();
    let tracks = &after.group(GROUP).unwrap().tracks;
    assert_eq!(after.edit_items(&tracks[1]), song.edit_items(&tracks[1]), "the tom is as it was");
    let kick = after.edit_items(&tracks[0]);
    let sounds = |at: f64| kick.iter().any(|item| item.position <= at && at < item.end());
    assert!(sounds(5.02), "{kick:?}");
    assert!(!sounds(8.05) && !sounds(19.9), "the stop stays: {kick:?}");
}

#[test]
fn what_plays_backwards_is_refused_not_cut_wrong() {
    let mut song = song();
    let backwards = Item {
        reversed: true,
        ..slice(1, 1, LANES.source, (0.0, 8.0, 0.0))
    };
    song.items.restore(ItemId(1), Some(backwards));
    let refused = EditingEngine::new(Memory::with([])).edit(song, fill());
    assert!(matches!(refused, Err(RequestError::Refused { .. })), "{refused:?}");
}

#[test]
fn a_lane_is_heard_through_its_stretch_markers_and_backwards() {
    // One click, 2 s into the recording.
    let mut click = vec![0.0; 4 * RATE as usize];
    click[2 * RATE as usize] = 1.0;
    let media = Memory::with([("1.wav", click)]);
    let heard_at = |item: Item| {
        let heard = audio::hear(&media, &[item], (0.0, 4.0)).unwrap();
        let loudest = heard.samples.iter().position(|sample| *sample > 0.9).expect("the click");
        heard.time(loudest)
    };
    let plain = slice(1, 1, LANES.source, (0.0, 3.0, 0.0));
    let marked = Item {
        stretch_markers: vec![StretchMarker::new(0.0, 0.0), StretchMarker::new(1.0, 2.0)],
        ..plain.clone()
    };
    let backwards = Item {
        reversed: true,
        ..plain.clone()
    };
    assert_eq!(heard_at(plain), 2.0);
    assert!((heard_at(marked) - 1.0).abs() < 1e-3);
    assert!((heard_at(backwards) - 1.0).abs() < 1e-3);
}
