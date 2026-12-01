//! `process` never allocates or frees, counted on the thread that runs it,
//! while another thread edits the item and the player follows it as fast
//! as it can (each edit cooked and published). The playhead loops round
//! every two seconds and stops now and then.

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
};

use dmx::Dmx;
use dmx_encode::{PatchTable, VenueFixture};
use fixture::{Attribute, ColorChannel};
use item::{ItemId, ItemPlayer, Song};
use lighting_item::{Clip, ClipContent, ClipId, Edit, Lane, LaneId, LightingItem};
use lighting_item_player::{Follower, LightingItemPlayer, LightingSource};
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
                attr: Attribute::ColorAdd { channel: ColorChannel::Red },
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

#[test]
fn processing_allocates_nothing_while_the_item_is_edited() {
    let (controller, mut processor) = LightingItemPlayer::new();
    let source = LightingSource::default();
    source.set(stage(), &show());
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
    follower.follow(&[&item(1.0)], &Song { tempo: &tempo, timebases: &timebases });
    assert!(follower.wait_cooked(std::time::Duration::from_secs(30)), "cooked");
    let done = Arc::new(AtomicBool::new(false));
    let editor = {
        let done = done.clone();
        thread::spawn(move || {
            let tempo = TempoMap::constant(120.0, TimeSignature::COMMON);
            let timebases = Timebases::default();
            let mut n = 0_u32;
            while !done.load(Ordering::Relaxed) {
                let edited = item(f64::from(n % 4));
                follower.follow(&[&edited], &Song { tempo: &tempo, timebases: &timebases });
                n += 1;
            }
            n
        })
    };
    let sent = architect::rt::assert_no_alloc(|| {
        let mut block = Block::new(0, 256, RATE);
        let mut sent = 0_usize;
        for n in 0..20_000_i64 {
            rig.clear_inputs(256);
            if let Some(input) = rig.input::<Timeline>(0) {
                input.push(TimelineEvent {
                    offset: 0,
                    position: Samples((n * 256) % 96_000),
                    playing: n % 1_000 < 900,
                    bpm: 120.0,
                    metronome: false,
                });
            }
            rig.run(&mut processor, &block);
            sent += rig.output::<Dmx>(0).map_or(0, |out| out.len());
            block = block.next();
        }
        sent
    });
    done.store(true, Ordering::Relaxed);
    let edits = editor.join().expect("the editor finished");
    assert!(edits > 0 && sent > 0, "it sent {sent} DMX events while {edits} edits were cooked and published");
}
