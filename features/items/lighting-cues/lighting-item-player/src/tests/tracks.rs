//! Two lighting tracks play as one show: their clips stack by the item
//! rule (by priority, then the later track on top, a dimmer the higher
//! within one priority), not "whichever track the outlet merges last".

use crate::{Follower, LightingItemPlayer, LightingItemPlayerProcessor, LightingSource};
use dmx::{Dmx, Universe};
use dmx_encode::{PatchTable, VenueFixture};
use fixture::{Attribute, ColorChannel};
use item::{Item, ItemId, ItemPlayer, Song};
use lighting_item::{Clip, ClipContent, ClipId, Edit, Lane, LaneId, LightingItem};
use processor::{Format, Rig};
use show::{CueId, CueListId};
use show_cook::Stage;
use tempo_map::{TempoMap, TimeSignature};
use time::{Block, SampleRate, Samples};
use timebase::Timebases;
use track::TrackId;
use transport::{Timeline, TimelineEvent};

const RATE: SampleRate = SampleRate::constant(48_000);

fn stage() -> Stage {
    let data = lighting_data::root().join("data");
    let mut library = light_fixture::Library::load_dir(data.join("fixtures"));
    library.load_aliases(data.join("gdtf/aliases.json"));
    let record = VenueFixture {
        chan: Some(1),
        manufacturer: Some("Uking".into()),
        model: Some("Par".into()),
        universe: Some(1),
        address: Some(1),
        ..VenueFixture::default()
    };
    let table = PatchTable::from_venue(&[record], &library);
    Stage {
        defaults: table.defaults(),
        table,
        ..Stage::default()
    }
}

/// Cue 1: full, red. Cue 2: half, blue. Cue 3: the dimmer down, nothing else.
fn show() -> Vec<show::CueList> {
    let cue = |name: &str, level: f32, colour: Option<ColorChannel>| light_show::Cue {
        name: name.into(),
        values: std::iter::once(light_show::CueValue {
            chan: 1,
            attr: Attribute::Dimmer,
            value: level,
        })
        .chain(colour.map(|channel| light_show::CueValue {
            chan: 1,
            attr: Attribute::ColorAdd { channel },
            value: 1.0,
        }))
        .collect(),
        ..light_show::Cue::default()
    };
    let list = light_show::CueList {
        cues: vec![
            cue("red", 1.0, Some(ColorChannel::Red)),
            cue("blue", 0.5, Some(ColorChannel::Blue)),
            cue("dark", 0.0, None),
        ],
        ..light_show::CueList::default()
    };
    vec![light_show::contract::list_to_contract(&list, CueListId(1), 1)]
}

/// An item on `track` playing cue `cue` for its whole length, at `priority`.
fn item(id: u64, track: u64, cue: u64, priority: u8) -> Item {
    let lane = LaneId(1);
    let read = LightingItem {
        lanes: vec![Lane::new(lane, "Wash")],
        ..LightingItem::default()
    }
    .apply(&Edit::AddClip {
        clip: Clip {
            priority,
            ..Clip::new(
                ClipId(1),
                lane,
                0.0,
                8.0,
                ClipContent::Cue {
                    list: CueListId(1),
                    cue: CueId(cue),
                },
            )
        },
    })
    .unwrap();
    read.item(ItemId(id), TrackId(track), 0.0, 4.0)
}

struct Track {
    follower: Follower,
    processor: LightingItemPlayerProcessor,
    rig: Rig,
}

fn track(source: &LightingSource) -> Track {
    let (controller, processor) = LightingItemPlayer::offline();
    let rig = Rig::new(
        &processor,
        &Format {
            max_frames: 256,
            channels: 1,
            events: 64,
        },
    );
    Track {
        follower: Follower::new(controller, RATE, 40, source.clone()),
        processor,
        rig,
    }
}

/// Play both tracks to 1 s, merging their DMX into `universe` as the outlet
/// does, which holds what it was sent from block to block (track 1
/// connected first, so on one frame track 2's would win): `(dimmer, red,
/// blue)` at the end, and how many events track 2 sent.
fn play(one: &mut Track, two: &mut Track, universe: &mut Universe) -> ((u8, u8, u8), usize) {
    let mut from_two = 0;
    let mut block = Block::new(0, 256, RATE);
    while block.start < 48_000 {
        for (n, track) in [&mut *one, &mut *two].into_iter().enumerate() {
            track.rig.clear_inputs(256);
            track.rig.input::<Timeline>(0).unwrap().push(TimelineEvent {
                offset: 0,
                position: Samples(block.start as i64),
                playing: true,
                bpm: 120.0,
                metronome: false,
                rate: 1.0,
                fraction: 0.0,
                looping: Default::default(),
                meter: Default::default(),
            });
            track.rig.run(&mut track.processor, &block);
            let out = track.rig.output::<Dmx>(0).unwrap();
            if n == 1 {
                from_two += out.len();
            }
            universe.apply(out);
        }
        block = block.next();
    }
    let par = stage();
    let map = &par.table.by_chan(1).unwrap().map;
    let at = |attr: Attribute| universe.levels[usize::from(map.offset_of(&attr).unwrap())];
    (
        (
            at(Attribute::Dimmer),
            at(Attribute::ColorAdd {
                channel: ColorChannel::Red,
            }),
            at(Attribute::ColorAdd {
                channel: ColorChannel::Blue,
            }),
        ),
        from_two,
    )
}

fn follow(one: &Track, two: &Track, items_one: &[Item], items_two: &[Item]) {
    let (tempo, timebases) = (TempoMap::constant(120.0, TimeSignature::COMMON), Timebases::default());
    let song = Song::new(&tempo, &timebases);
    one.follower.follow(&items_one.iter().collect::<Vec<_>>(), &song);
    two.follower.follow(&items_two.iter().collect::<Vec<_>>(), &song);
}

#[test]
fn two_lighting_tracks_stack_by_the_item_rule() {
    let source = LightingSource::default();
    source.set(stage(), &show());
    let (mut one, mut two) = (track(&source), track(&source));
    let mut universe = Universe::new(1);

    // Track 1 red at full, track 2 blue at half, one priority: the colour
    // of both (each sets its own), the dimmer the higher. "Track 2 merged
    // last wins" would have been half, and track 1's red gone.
    follow(&one, &two, &[item(1, 1, 1, 2)], &[item(2, 2, 2, 2)]);
    let (wire, from_two) = play(&mut one, &mut two, &mut universe);
    assert_eq!(wire, (255, 255, 255));
    assert_eq!(from_two, 0, "the second track's player sends nothing: the first plays both");

    // Track 2's dark at a higher priority is on top: its dimmer wins.
    let mut quiet = item(2, 2, 3, 3);
    quiet.id = ItemId(2);
    follow(&one, &two, &[item(1, 1, 1, 2)], &[quiet]);
    let ((dimmer, red, _), _) = play(&mut one, &mut two, &mut universe);
    assert_eq!(dimmer, 0, "priority 3 takes the dimmer over");
    assert!(red > 200, "track 1's red stays: {red}");
}

/// The only lighting track muted: its look goes, and the desk still plays.
#[test]
fn with_the_only_track_muted_the_look_goes_and_the_hand_still_plays() {
    let source = LightingSource::default();
    source.set(stage(), &show());
    let (mut one, mut two) = (track(&source), track(&source));
    let mut universe = Universe::new(1);
    follow(&one, &two, &[item(1, 1, 1, 2)], &[]);
    assert_eq!(play(&mut one, &mut two, &mut universe).0.0, 255);

    follow(&one, &two, &[], &[]);
    let ((dimmer, ..), _) = play(&mut one, &mut two, &mut universe);
    assert_eq!(dimmer, 0, "nothing plays it now");

    source.take_hand(Some((CueListId(1), CueId(2))));
    let ((dimmer, _, blue), _) = play(&mut one, &mut two, &mut universe);
    assert!(dimmer > 100 && blue > 100, "{dimmer}, {blue}");
}

/// The track that led loses its lighting and its player leaves the graph:
/// the other track's plays, and it does by hand with nothing on it either.
#[test]
fn a_leader_out_of_the_graph_leads_no_more() {
    let source = LightingSource::default();
    source.set(stage(), &show());
    let (one, mut two) = (track(&source), track(&source));
    let mut idle = track(&LightingSource::default());
    let mut universe = Universe::new(1);
    follow(&one, &two, &[item(1, 1, 1, 2)], &[item(2, 2, 2, 2)]);

    source.set_parked(TrackId(1), true);
    follow(&one, &two, &[], &[item(2, 2, 2, 2)]);
    let ((dimmer, red, blue), sent) = play(&mut idle, &mut two, &mut universe);
    assert!(sent > 0 && (127..=128).contains(&dimmer), "{sent} events, dimmer {dimmer}");
    assert_eq!((red, blue), (0, 255), "track 2's cue alone");

    follow(&one, &two, &[], &[]);
    source.take_hand(Some((CueListId(1), CueId(1))));
    let ((dimmer, ..), _) = play(&mut idle, &mut two, &mut universe);
    assert_eq!(dimmer, 255, "a cue by hand on the player that's there");
}

/// A muted track's player out of the graph (a song with no lighting on it)
/// and in again: a cue by hand still plays on it.
#[test]
fn a_muted_tracks_player_back_in_the_graph_plays_a_hand() {
    let source = LightingSource::default();
    source.set(stage(), &show());
    let (one, two) = (track(&source), track(&source));
    let (mut one, mut idle) = (one, track(&LightingSource::default()));
    let mut universe = Universe::new(1);
    follow(&one, &two, &[item(1, 1, 1, 2)], &[]);
    source.set_parked(TrackId(1), true);
    follow(&one, &two, &[], &[]);
    source.set_parked(TrackId(1), false);
    follow(&one, &two, &[], &[]);
    source.take_hand(Some((CueListId(1), CueId(1))));
    let ((dimmer, ..), _) = play(&mut one, &mut idle, &mut universe);
    assert_eq!(dimmer, 255);
}

/// A cue taken by hand is the show there: what the cues before it set and it
/// doesn't tracks into it, however it's reached.
#[test]
fn a_cue_taken_by_hand_has_what_tracks_into_it() {
    for before in [None, Some(CueId(1)), Some(CueId(3))] {
        let source = LightingSource::default();
        source.set(stage(), &show());
        let (mut one, mut two) = (track(&source), track(&source));
        let mut universe = Universe::new(1);
        follow(&one, &two, &[item(1, 1, 1, 2)], &[]);
        follow(&one, &two, &[], &[]);
        if let Some(before) = before {
            source.take_hand(Some((CueListId(1), before)));
            play(&mut one, &mut two, &mut universe);
        }
        source.take_hand(Some((CueListId(1), CueId(2))));
        let ((dimmer, red, blue), _) = play(&mut one, &mut two, &mut universe);
        assert_eq!((red, blue), (255, 255), "after {before:?}: cue 1's red under cue 2's blue");
        assert!((127..=128).contains(&dimmer), "after {before:?}: {dimmer}");
    }
}
