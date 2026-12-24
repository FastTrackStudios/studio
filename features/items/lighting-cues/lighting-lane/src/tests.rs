use super::*;
use item::ItemId;
use lighting_item::{Clip, ClipContent, ClipId, Lane as LightLane, LaneId, LightingItem};
use tempo_map::{TempoMap, TimeSignature};
use track::{Track, TrackId};

/// A lighting item on `track` from `at`, playing look `look` over its
/// first four beats.
fn lights(id: u64, track: TrackId, at: f64, look: &str) -> item::Item {
    let mut lights = LightingItem {
        lanes: vec![LightLane::new(LaneId(1), "Wash")],
        ..LightingItem::default()
    };
    let clip = Clip::new(ClipId(1), LaneId(1), 0.0, 4.0, ClipContent::Look { look: look.into() });
    lights.clips.insert(clip.id, clip);
    lights.item(ItemId(id), track, at, 4.0)
}

/// A lane by its name, and each item's start, name and page.
type Drawn<'a> = (&'a str, Vec<(f64, &'a str, &'a str)>);

#[test]
fn each_track_with_lighting_is_a_lane_of_its_items_named_by_what_they_play() {
    let tracks = [
        Track::new(TrackId(1), "Looks"),
        Track::new(TrackId(2), "Reference"),
        Track::new(TrackId(3), "Hits 1"),
    ];
    let items = [
        lights(1, TrackId(3), 8.0, "Strobe"),
        lights(2, TrackId(1), 4.0, "Chorus"),
        lights(3, TrackId(1), 0.0, "Verse"),
    ];
    let tempo = TempoMap::constant(120.0, TimeSignature::default());
    let show = show::ShowDocument::default();
    let made = lanes(Show {
        items: &items,
        tracks: &tracks,
        show: &show,
        tempo: &tempo,
    });
    let shown: Vec<Drawn<'_>> = made
        .iter()
        .map(|lane| {
            (
                lane.name.as_str(),
                lane.items.iter().map(|item| (item.start, item.name.as_str(), item.page)).collect(),
            )
        })
        .collect();
    assert_eq!(
        shown,
        [
            ("Looks", vec![(0.0, "Verse", "item.lighting"), (4.0, "Chorus", "item.lighting")]),
            ("Hits 1", vec![(8.0, "Strobe", "item.lighting")])
        ],
        "no lane for a track with no lighting"
    );
    assert!(
        made.iter().flat_map(|lane| &lane.items).all(|item| item.fill.is_some()),
        "each draws its clips"
    );
    assert!(
        made.iter().all(|lane| lane.height == LANE_HEIGHT),
        "one inner lane each: the least height"
    );
}

#[test]
fn an_items_clips_are_where_they_play_on_the_tempo_map() {
    // At 120 bpm four beats are two seconds.
    let item = lights(1, TrackId(1), 3.0, "Chorus");
    let tempo = TempoMap::constant(120.0, TimeSignature::default());
    let show = show::ShowDocument::default();
    let preview = lighting_item_preview::preview(&item, &show, &tempo, &ShowColours::of(&show)).expect("a lighting item");
    assert_eq!(preview.lanes, ["Wash"]);
    let clip = &preview.clips[0];
    assert_eq!((clip.lane, clip.start, clip.length, clip.name.as_str()), (0, 0.0, 2.0, "Chorus"));
}

mod timeline;
