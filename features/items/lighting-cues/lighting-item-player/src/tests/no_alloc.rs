//! `process`, with the lighting tick inline (so every frame is evaluated
//! on the counted thread), never allocates or frees while another thread
//! edits the item and the player follows it as fast as it can (each edit
//! built and handed over) and four more threads spin on the CPU. The
//! playhead loops round every two seconds and stops now and then. The loop
//! runs until enough edits were made, counted, never timed. Once with a
//! cue on one par; once on Room 138 with effects pressed over a look, as
//! a desk's FX columns play (a chase over the wall bars' level, a colour
//! cycle and a strobe chase on the tower lamps: an effect played over the
//! layers below, the colour it moves, the towers' one strobe byte).

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU32, Ordering},
    },
    thread,
};

use crate::{Follower, LightingItemPlayer, LightingSource};
use dmx::Dmx;
use dmx_encode::{PatchTable, VenueFixture};
use fixture::{Attribute, ColorChannel};
use item::{ItemId, ItemPlayer, Song};
use lighting_item::{Clip, ClipContent, ClipId, Edit, Lane, LaneId, LightingItem};
use processor::{Format, Rig};
use show::{CueId, CueListId};
use show_cook::Stage;
use tempo_map::{TempoMap, TimeSignature};
use time::{Block, SampleRate, Samples};
use timebase::Timebases;
use track::TrackId;
use transport::{Timeline, TimelineEvent};

architect::rt::count_allocations!();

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

fn show() -> Vec<show::CueList> {
    let cue = light_show::Cue {
        name: "red".into(),
        values: vec![
            light_show::CueValue {
                chan: 1,
                attr: Attribute::Dimmer,
                value: 1.0,
            },
            light_show::CueValue {
                chan: 1,
                attr: Attribute::ColorAdd {
                    channel: ColorChannel::Red,
                },
                value: 1.0,
            },
        ],
        ..light_show::Cue::default()
    };
    let list = light_show::CueList {
        cues: vec![cue],
        ..light_show::CueList::default()
    };
    vec![light_show::contract::list_to_contract(&list, CueListId(1), 1)]
}

fn item(fade: f64) -> item::Item {
    let lane = LaneId(1);
    let mut read = LightingItem {
        lanes: vec![Lane::new(lane, "Wash")],
        ..LightingItem::default()
    };
    let content = ClipContent::Cue {
        list: CueListId(1),
        cue: CueId(1),
    };
    read = read
        .apply(&Edit::AddClip {
            clip: Clip {
                fade_in: fade,
                ..Clip::new(ClipId(1), lane, 0.0, 4.0, content)
            },
        })
        .unwrap();
    read.item(ItemId(1), TrackId(1), 0.0, 2.0)
}

/// Room 138 with Studio's profile: its effects, palettes and rig.
fn room138() -> Stage {
    let data = lighting_data::root().join("data");
    let mut library = light_fixture::Library::load_dir(data.join("fixtures"));
    library.load_aliases(data.join("gdtf/aliases.json"));
    Stage::from_venue(
        &data.join("venues/room138-cbu"),
        &data.join("profiles/ignition.ig-profile"),
        &library,
    )
    .expect("Room 138 reads")
}

/// A look on the wall bars and the tower lamps (a level and a colour) with
/// effects over it, the chase's length `n % 4` beats longer each edit.
fn effects(n: u32) -> item::Item {
    use lighting_item::{Palettes, PresetKind, TimingOverride};
    use palette::Target;
    let look = |colour: &str| ClipContent::Preset {
        kind: PresetKind::Set,
        name: format!("{colour} look"),
        palettes: Palettes {
            colour: Some(colour.into()),
            level: Some(0.6),
            ..Palettes::default()
        },
    };
    let effect = |name: &str| ClipContent::Effect {
        effect: name.into(),
        bars: None,
        params: std::collections::BTreeMap::new(),
        tricks: None,
        trick_preset: None,
        timing: TimingOverride::default(),
    };
    let lanes = [
        ("Wall Bars", look("Blue")),
        ("Wall Bars", effect("chase")),
        ("Tower Lamps", look("Red")),
        ("Tower Lamps", effect("colour cycle")),
        ("Tower Lamps", effect("strobe chase")),
    ];
    let mut read = LightingItem::default();
    for (n_lane, (group, content)) in lanes.into_iter().enumerate() {
        let lane = LaneId(u32::try_from(n_lane + 1).unwrap());
        read.lanes.push(Lane {
            target: Some(Target::Group(group.into())),
            ..Lane::new(lane, group)
        });
        let length = if n_lane == 1 { 4.0 + f64::from(n % 4) } else { 8.0 };
        read = read
            .apply(&Edit::AddClip {
                clip: Clip::new(ClipId(lane.0), lane, 0.0, length, content),
            })
            .unwrap();
    }
    read.item(ItemId(1), TrackId(1), 0.0, 2.0)
}

#[test]
fn processing_allocates_nothing_while_the_item_is_edited() {
    allocates_nothing(stage(), &show(), |n| item(f64::from(n % 4)));
}

#[test]
fn effects_over_a_look_allocate_nothing_while_the_item_is_edited() {
    allocates_nothing(room138(), &[], effects);
}

/// `process` on `stage` with `lists`, an editor making `made(n)` as fast as
/// it can: nothing allocated on the counted thread.
fn allocates_nothing(stage: Stage, lists: &[show::CueList], made: fn(u32) -> item::Item) {
    let (controller, mut processor) = LightingItemPlayer::offline();
    let source = LightingSource::default();
    source.set(stage, lists);
    let follower = Follower::new(controller, RATE, 40, source);
    let mut rig = Rig::new(
        &processor,
        &Format {
            max_frames: 256,
            channels: 1,
            events: 256,
        },
    );
    // Something to play before the editor starts.
    let (tempo, timebases) = (TempoMap::constant(120.0, TimeSignature::COMMON), Timebases::default());
    follower.follow(&[&made(0)], &Song::new(&tempo, &timebases));
    let done = Arc::new(AtomicBool::new(false));
    let edits_made = Arc::new(AtomicU32::new(0));
    let spinners: Vec<_> = (0..4_u64)
        .map(|i| {
            let done = done.clone();
            thread::spawn(move || {
                let mut x = i + 1;
                while !done.load(Ordering::Relaxed) {
                    for _ in 0..10_000 {
                        x = x.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
                    }
                    std::hint::black_box(x);
                }
            })
        })
        .collect();
    let editor = {
        let (done, counted) = (done.clone(), edits_made.clone());
        thread::spawn(move || {
            let tempo = TempoMap::constant(120.0, TimeSignature::COMMON);
            let timebases = Timebases::default();
            let mut n = 0_u32;
            while !done.load(Ordering::Relaxed) {
                let edited = made(n);
                follower.follow(&[&edited], &Song::new(&tempo, &timebases));
                counted.fetch_add(1, Ordering::Relaxed);
                n += 1;
            }
            n
        })
    };
    let sent = architect::rt::assert_no_alloc(|| {
        let mut block = Block::new(0, 256, RATE);
        let mut sent = 0_usize;
        let mut n = 0_i64;
        while n < 20_000 || edits_made.load(Ordering::Relaxed) < 200 {
            rig.clear_inputs(256);
            if let Some(input) = rig.input::<Timeline>(0) {
                input.push(TimelineEvent {
                    offset: 0,
                    position: Samples((n * 256) % 96_000),
                    playing: n % 1_000 < 900,
                    bpm: 120.0,
                    quarters_past: 0.0,
                    metronome: false,
                    rate: 1.0,
                    fraction: 0.0,
                    looping: Default::default(),
                    meter: Default::default(),
                });
            }
            rig.run(&mut processor, &block);
            sent += rig.output::<Dmx>(0).map_or(0, |out| out.len());
            block = block.next();
            n += 1;
        }
        sent
    });
    done.store(true, Ordering::Relaxed);
    let edits = editor.join().expect("the editor finished");
    for spinner in spinners {
        spinner.join().expect("a spinner finished");
    }
    println!("{sent} DMX events, no allocation, while {edits} edits were built and handed over");
    assert!(
        edits >= 200 && sent > 0,
        "it sent {sent} DMX events while {edits} edits were built and handed over"
    );
}
