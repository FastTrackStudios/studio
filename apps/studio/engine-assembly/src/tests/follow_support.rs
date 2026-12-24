//! A lit song for following tests: four pars, a lighting item whose red
//! fades in over its first two beats and whose blue comes in at beat 4,
//! so its frames differ with the place (the fixture `lighting.rs` uses).

use std::collections::BTreeMap;

use fixture::{Attribute, ChannelMap, ColorChannel, Fixture, FixtureLibrary, FixtureType};
use item::ItemId;
use lighting_item::{Clip, ClipContent, ClipId, Edit, Lane, LaneId, LightingItem};
use palette::Target;
use patch::{DmxAddress, Group, Patched};
use project::{Parts, ProjectState};
use show::{CueId, CueListId, ShowDocument};
use track::{Track, TrackId};

fn par() -> FixtureType {
    let colour = |offset, channel| (offset, Attribute::ColorAdd { channel });
    FixtureType::new(
        "Par",
        "4ch",
        ChannelMap::new(
            4,
            vec![
                (0, Attribute::Dimmer),
                colour(1, ColorChannel::Red),
                colour(2, ColorChannel::Green),
                colour(3, ColorChannel::Blue),
            ],
        ),
    )
}

fn show() -> ShowDocument {
    let cue = |id: u64| {
        let colour = if id == 1 { ColorChannel::Red } else { ColorChannel::Blue };
        light_show::Cue {
            name: format!("cue {id}"),
            values: (1..=4)
                .flat_map(|chan| {
                    [(Attribute::Dimmer, 1.0), (Attribute::ColorAdd { channel: colour }, 1.0)]
                        .into_iter()
                        .map(move |(attr, value)| light_show::CueValue { chan, attr, value })
                })
                .collect(),
            ..light_show::Cue::default()
        }
    };
    let list = light_show::CueList {
        name: "song".into(),
        cues: vec![cue(1), cue(2)],
        ..light_show::CueList::default()
    };
    ShowDocument {
        lists: vec![light_show::contract::list_to_contract(&list, CueListId(1), 1)],
        ..ShowDocument::default()
    }
}

fn lights() -> LightingItem {
    let (left, right) = (LaneId(1), LaneId(2));
    let mut item = LightingItem {
        lanes: vec![
            Lane {
                target: Some(Target::Group("Left".into())),
                ..Lane::new(left, "Left")
            },
            Lane {
                target: Some(Target::Group("Right".into())),
                ..Lane::new(right, "Right")
            },
        ],
        clips: BTreeMap::new(),
    };
    let cue = |id| ClipContent::Cue {
        list: CueListId(1),
        cue: CueId(id),
    };
    for clip in [
        Clip {
            fade_in: 2.0,
            ..Clip::new(ClipId(1), left, 0.0, 8.0, cue(1))
        },
        Clip {
            intensity: 0.5,
            fade_out: 4.0,
            ..Clip::new(ClipId(2), right, 4.0, 8.0, cue(2))
        },
    ] {
        item = item.apply(&Edit::AddClip { clip }).unwrap();
    }
    item
}

/// The song: its lighting item from 1 s for 8 s (120 bpm: beats 2 to 18).
pub fn lit_song() -> ProjectState {
    lit_song_from(1.0)
}

/// The same song with its lighting item from `start` seconds: another
/// song, whose frames at a place differ.
pub fn lit_song_from(start: f64) -> ProjectState {
    let (fixtures, refused) = FixtureLibrary::from_types([par()]);
    assert!(refused.is_empty());
    let pars = (1..=4_u16).map(|chan| Patched {
        addresses: vec![DmxAddress {
            universe: 1,
            start_channel: 1 + 4 * (chan - 1),
        }],
        ..Patched::new(Fixture {
            chan: u32::from(chan),
            fixture_type: "Par".into(),
            mode: "4ch".into(),
            name: String::new(),
        })
    });
    let groups = [
        Group {
            name: "Left".into(),
            chans: vec![1, 2],
        },
        Group {
            name: "Right".into(),
            chans: vec![3, 4],
        },
    ];
    ProjectState::from(Parts {
        tracks: vec![Track::new(TrackId(1), "Lights").into()],
        items: vec![lights().item(ItemId(1), TrackId(1), start, 8.0)],
        fixtures,
        patch: patch::Patch::from_parts("", pars, groups, []),
        show: show(),
        ..Parts::default()
    })
}
