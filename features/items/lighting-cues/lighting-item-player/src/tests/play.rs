//! The lighting item player by hand: `process` called block by block with
//! the transport's timeline on its input. What it sends is compared, frame
//! by frame, with what `lighting-item`'s pure function predicts: at each
//! frame's last sample, the item's contributions, each clip's cue values
//! on its lane's fixtures with its level on the dimmer, stacked in order
//! over the rest values, and encoded. No device, thread or sleep.

use std::collections::{BTreeMap, HashMap};

use crate::{Follower, LightingItemPlayer, LightingSource};
use dmx::{DmxEvent, Universe};
use dmx_encode::{PatchTable, Universes, VenueFixture, encode_values};
use fixture::{Attribute, ChanId, ColorChannel};
use item::{Item, ItemId, ItemPlayer, Song};
use lighting_item::{Blend, Clip, ClipContent, ClipId, Contribution, Edit, Lane, LaneId, LightingItem};
use palette::Target;
use processor::{Format, Rig};
use show::{CueId, CueListId};
use show_cook::Stage;
use tempo_map::{TempoMap, TimeSignature};
use time::{Block, SampleRate, Samples, Seconds};
use timebase::Timebases;
use track::TrackId;
use transport::{Timeline, TimelineEvent};

const RATE: SampleRate = SampleRate::constant(48_000);
const HZ: u32 = 40;
const LEFT: LaneId = LaneId(1);
const RIGHT: LaneId = LaneId(2);

/// Four pars on universe 1; groups Left (1, 2) and Right (3, 4).
fn stage() -> Stage {
    let data = lighting_data::root().join("data");
    let mut library = light_fixture::Library::load_dir(data.join("fixtures"));
    library.load_aliases(data.join("gdtf/aliases.json"));
    let records: Vec<VenueFixture> = (1..=4_u16)
        .map(|chan| VenueFixture {
            chan: Some(u32::from(chan)),
            manufacturer: Some("Uking".into()),
            model: Some("Par".into()),
            universe: Some(1),
            address: Some(1 + 8 * (chan - 1)),
            ..VenueFixture::default()
        })
        .collect();
    let table = PatchTable::from_venue(&records, &library);
    Stage {
        defaults: table.defaults(),
        table,
        groups: vec![
            patch::Group {
                name: "Left".into(),
                chans: vec![1, 2],
            },
            patch::Group {
                name: "Right".into(),
                chans: vec![3, 4],
            },
        ],
        ..Stage::default()
    }
}

/// What each cue sets on every par: red is cue 1, blue cue 2.
fn cue_values(cue: CueId) -> Vec<(Attribute, f32)> {
    let colour = if cue == CueId(1) { ColorChannel::Red } else { ColorChannel::Blue };
    vec![(Attribute::Dimmer, 1.0), (Attribute::ColorAdd { channel: colour }, 1.0)]
}

fn show() -> Vec<show::CueList> {
    let cue = |id: u64| light_show::Cue {
        name: format!("cue {id}"),
        fade_secs: 0.0,
        values: (1..=4)
            .flat_map(|chan| {
                cue_values(CueId(id))
                    .into_iter()
                    .map(move |(attr, value)| light_show::CueValue { chan, attr, value })
            })
            .collect(),
        ..light_show::Cue::default()
    };
    let list = light_show::CueList {
        name: "song".into(),
        cues: vec![cue(1), cue(2)],
        ..light_show::CueList::default()
    };
    vec![light_show::contract::list_to_contract(&list, CueListId(1), 1)]
}

/// Two lanes: Left plays red for two bars fading in over two beats; Right
/// plays blue at half from beat 4 to beat 12, fading out over its last four.
fn lights() -> LightingItem {
    let mut item = LightingItem {
        lanes: vec![
            Lane {
                target: Some(Target::Group("Left".into())),
                ..Lane::new(LEFT, "Left")
            },
            Lane {
                target: Some(Target::Group("Right".into())),
                ..Lane::new(RIGHT, "Right")
            },
        ],
        clips: BTreeMap::new(),
    };
    let red = ClipContent::Cue {
        list: CueListId(1),
        cue: CueId(1),
    };
    let blue = ClipContent::Cue {
        list: CueListId(1),
        cue: CueId(2),
    };
    for clip in [
        Clip {
            fade_in: 2.0,
            ..Clip::new(ClipId(1), LEFT, 0.0, 8.0, red)
        },
        Clip {
            intensity: 0.5,
            fade_out: 4.0,
            ..Clip::new(ClipId(2), RIGHT, 4.0, 8.0, blue.clone())
        },
        Clip {
            blend: Blend::Htp,
            priority: 3,
            ..Clip::new(ClipId(3), LEFT, 10.0, 2.0, blue)
        },
    ] {
        item = item.apply(&Edit::AddClip { clip }).unwrap();
    }
    item
}

fn tempo() -> TempoMap {
    TempoMap::constant(120.0, TimeSignature::COMMON)
}

/// What the pure function says frame `k` holds: the item's contributions
/// at the frame's last sample, each clip's cue values on its lane's
/// fixtures (dimmer × its level), stacked in order over the rest values.
fn predicted(stage: &Stage, item: &Item, k: u64) -> Universes {
    let read = LightingItem::from_data(&item.data).unwrap();
    let shows = show_player::frame_start(k + 1, RATE.hz(), HZ) - 1;
    let at = RATE.seconds(Samples(shows as i64));
    let contributions: Vec<Contribution> = read.contributions(item, at, &tempo(), &|_| None);
    let mut values: HashMap<(ChanId, Attribute), f32> = HashMap::new();
    for c in &contributions {
        let ClipContent::Cue { cue, .. } = c.content else {
            panic!("cues only")
        };
        let on = match &c.target {
            Some(Target::Group(name)) => stage.groups.iter().find(|g| &g.name == name).unwrap().chans.clone(),
            _ => vec![1, 2, 3, 4],
        };
        for chan in on {
            for (attr, value) in cue_values(cue) {
                let value = if attr == Attribute::Dimmer { value * c.level as f32 } else { value };
                match c.blend {
                    Blend::Htp => {
                        let slot = values.entry((chan, attr)).or_insert(value);
                        *slot = slot.max(value);
                    }
                    _ => {
                        values.insert((chan, attr), value);
                    }
                }
            }
        }
    }
    for (key, value) in &stage.defaults {
        values.entry(key.clone()).or_insert(*value);
    }
    let mut out = Universes::new();
    out.set_channels(encode_values(&stage.table, &values));
    out
}

/// The player and the transport it follows, run by hand from timeline 0.
struct Desk {
    follower: Follower,
    processor: crate::LightingItemPlayerProcessor,
    rig: Rig,
    block: Block,
    at: i64,
    sent: Vec<(i64, DmxEvent)>,
    source: LightingSource,
}

impl Desk {
    fn new(frames: u32) -> Desk {
        let (controller, processor) = LightingItemPlayer::offline();
        let source = LightingSource::default();
        source.set(stage(), &show());
        let rig = Rig::new(
            &processor,
            &Format {
                max_frames: frames,
                channels: 1,
                events: 1_024,
            },
        );
        Desk {
            follower: Follower::new(controller, RATE, HZ, source.clone()),
            source,
            processor,
            rig,
            block: Block::new(0, frames, RATE),
            at: 0,
            sent: Vec::new(),
        }
    }

    fn follow(&self, item: &Item) {
        let timebases = Timebases::default();
        self.follower.follow(&[item], &Song::new(&tempo(), &timebases));
        // Built here; the tick (inline) takes it before the next frame.
    }

    fn block(&mut self) {
        self.rig.clear_inputs(self.block.frames);
        assert!(self.rig.input::<Timeline>(0).unwrap().push(TimelineEvent {
            offset: 0,
            position: Samples(self.at),
            playing: true,
            bpm: 120.0,
            metronome: false,
            rate: 1.0,
            fraction: 0.0,
            looping: Default::default(),
            meter: Default::default(),
        }));
        self.rig.run(&mut self.processor, &self.block);
        for event in self.rig.output::<dmx::Dmx>(0).unwrap().iter() {
            self.sent.push((self.at + i64::from(event.offset), *event));
        }
        self.at += i64::from(self.block.frames);
        self.block = self.block.next();
    }

    /// Universe 1 after everything sent on samples up to `at`.
    fn state_at(&self, at: i64) -> [u8; 512] {
        let mut universe = Universe::new(1);
        for (_, event) in self.sent.iter().filter(|(when, _)| *when <= at) {
            universe.levels[usize::from(event.channel)] = event.level;
        }
        universe.levels
    }
}

fn start(k: u64) -> i64 {
    show_player::frame_start(k, RATE.hz(), HZ) as i64
}

/// The item from 1 s for 8 s: every frame from 0 to 10 s is what the pure
/// function predicts, through the fade in, the half-level blue fading
/// out, and the highest-wins blue on Left at the end.
#[test]
fn a_two_lane_item_plays_the_frames_its_contributions_predict() {
    let stage = stage();
    let item = lights().item(ItemId(1), TrackId(1), 1.0, 8.0);
    let mut desk = Desk::new(256);
    desk.follow(&item);
    let frames = 400; // 10 s
    while desk.at < start(frames) {
        desk.block();
    }
    let mut changing = 0;
    for k in 0..frames {
        let want = predicted(&stage, &item, k);
        let got = desk.state_at(start(k));
        assert_eq!(&got, want.universe(1).unwrap(), "frame {k}");
        if k > 0 && predicted(&stage, &item, k - 1) != want {
            changing += 1;
        }
    }
    assert!(changing > 100, "fades move the frames ({changing} change)");
}

/// An edit to a clip (the blue's intensity, half to full) shows from the
/// next frame after it's followed.
#[test]
fn an_edit_to_a_clip_shows_from_the_next_frame() {
    let stage = stage();
    let item = lights().item(ItemId(1), TrackId(1), 1.0, 8.0);
    let mut desk = Desk::new(256);
    desk.follow(&item);
    // Into the blue's steady part: beat 7 of the item, 4.5 s.
    while desk.at < RATE.samples(Seconds(4.5)).0 {
        desk.block();
    }
    let edited = lights()
        .apply(&Edit::SetClipIntensity {
            clip: ClipId(2),
            intensity: 1.0,
        })
        .unwrap()
        .item(ItemId(1), TrackId(1), 1.0, 8.0);
    desk.follow(&edited);
    let edited_at = desk.at;
    while desk.at < edited_at + 4_800 {
        desk.block();
    }
    // The block after the edit sends the frame under the playhead at once…
    let k = edited_at as u64 * u64::from(HZ) / u64::from(RATE.hz());
    assert_eq!(
        &desk.state_at(edited_at),
        predicted(&stage, &edited, k).universe(1).unwrap(),
        "on the block after the edit"
    );
    assert_ne!(
        predicted(&stage, &item, k),
        predicted(&stage, &edited, k),
        "the edit changes that frame"
    );
    // …and every frame after is the edited item's.
    for k in k + 1..k + 4 {
        assert_eq!(
            &desk.state_at(start(k)),
            predicted(&stage, &edited, k).universe(1).unwrap(),
            "frame {k}"
        );
    }
}

/// What a song's lights are built from, besides its items.
struct Lit {
    show: Vec<show::CueList>,
    tempo: TempoMap,
    safety: light_safety::SafetyRules,
    desk: playback::Desk,
    palettes: palette::Palettes,
}

impl Lit {
    fn new() -> Lit {
        Lit {
            show: show(),
            tempo: tempo(),
            safety: light_safety::SafetyRules::default(),
            desk: playback::Desk::default(),
            palettes: palette::Palettes::default(),
        }
    }

    fn cook(&self, item: &Item) -> crate::Cook<'_> {
        crate::Cook {
            stage: stage(),
            show: &self.show,
            timeline: vec![item.clone()],
            tempo: &self.tempo,
            safety: &self.safety,
            desk: &self.desk,
            palettes: &self.palettes,
        }
    }
}

/// A song's lights built ahead ([`LightingSource::cook`], as a setlist's
/// song is made ready) and offered as it comes in: the build takes it,
/// and it plays the frames the pure function predicts. One built from
/// other items is dropped, and the build is made as ever.
#[test]
fn lights_built_ahead_are_taken_when_made_from_the_same_items() {
    let stage = stage();
    let item = lights().item(ItemId(1), TrackId(1), 1.0, 8.0);
    let mut desk = Desk::new(256);
    let song = Lit::new();
    desk.source.offer(desk.source.cook(song.cook(&item), RATE, HZ));
    desk.follow(&item);
    assert_eq!(desk.source.offers_taken(), 1, "taken: nothing built when it came in");
    while desk.at < start(120) {
        desk.block();
    }
    for k in 0..120 {
        assert_eq!(
            &desk.state_at(start(k)),
            predicted(&stage, &item, k).universe(1).unwrap(),
            "frame {k}"
        );
    }

    let mut desk = Desk::new(256);
    let other = lights().item(ItemId(1), TrackId(1), 2.0, 8.0);
    desk.source.offer(desk.source.cook(song.cook(&item), RATE, HZ));
    desk.follow(&other);
    assert_eq!(desk.source.offers_taken(), 0, "made from other items: dropped");
    while desk.at < start(120) {
        desk.block();
    }
    for k in 0..120 {
        assert_eq!(
            &desk.state_at(start(k)),
            predicted(&stage, &other, k).universe(1).unwrap(),
            "frame {k}"
        );
    }
}

const COLOUR: playback::ColumnId = playback::ColumnId(1);

/// A desk with a colour for the left (Red, Blue), and an item whose lane
/// presses Red on it for the whole song.
fn pressing() -> (Lit, Item) {
    use palette::{Body, Colour, Palette, PaletteKind, PaletteRef};
    use playback::{Column, Content, Entry, EntryId, Family, Mode};
    let palette = |id: u32, name: &str| Entry {
        id: EntryId(id),
        name: name.into(),
        content: Content::Palette {
            palette: PaletteRef {
                kind: PaletteKind::Colour,
                name: name.into(),
            },
        },
        mode: Mode::Latch,
        releases_all: false,
        tags: Vec::new(),
    };
    let mut song = Lit::new();
    song.palettes = palette::Palettes {
        palettes: vec![
            Palette::new("Red", Body::Colour(Colour::rgb(1.0, 0.0, 0.0))),
            Palette::new("Blue", Body::Colour(Colour::rgb(0.0, 0.0, 1.0))),
        ],
        ..Default::default()
    };
    song.desk.columns = vec![Column {
        entries: vec![palette(1, "Red"), palette(2, "Blue")],
        ..Column::new(COLOUR, "Left colour", Some(Target::Group("Left".into())), Family::Colour)
    }];
    let press = Clip::new(ClipId(1), LEFT, 0.0, 32.0, ClipContent::Press { entry: "Red".into() });
    let lighting = LightingItem {
        lanes: vec![Lane {
            column: Some(COLOUR),
            ..Lane::new(LEFT, "Left colour")
        }],
        clips: [(press.id, press)].into_iter().collect(),
    };
    (song, lighting.item(ItemId(1), TrackId(1), 0.0, 16.0))
}

fn hand(song: &Lit, live: &playback::Live, press: playback::PlaybackAction) -> playback::Live {
    let by = playback::Owner::Hand { by: "JT".into() };
    live.apply(&song.desk, &press, &by, 0.0).unwrap()
}

/// With a column the song presses held by hand, a black out or a master is
/// laid over the lights: the song isn't built again for it. Letting the
/// column go is.
#[test]
fn a_press_beside_a_held_column_builds_nothing() {
    use playback::{EntryId, PlaybackAction};
    let (song, item) = pressing();
    let mut desk = Desk::new(256);
    desk.source.set_desk(&song.desk, &song.palettes);
    desk.follow(&item);
    let held = hand(
        &song,
        &playback::Live::default(),
        PlaybackAction::SelectEntry {
            column: COLOUR,
            entry: EntryId(2),
        },
    );
    let before = desk.source.builds();
    desk.source.set_live(held.clone());
    assert_eq!(desk.source.builds(), before + 1, "the song's own press is cut");
    let mut live = held.clone();
    for on in [true, false, true, false] {
        live = hand(&song, &live, PlaybackAction::HoldOverShow { on });
        desk.source.set_live(live.clone());
        desk.block();
    }
    live.masters.fx_speed = 2.0;
    desk.source.set_live(live);
    assert_eq!(desk.source.builds(), before + 1, "nothing of the song's changed");
    desk.source.set_live(playback::Live::default());
    assert_eq!(desk.source.builds(), before + 2, "its press plays again");
}

/// Something pressed since a song's lights were built ahead (a black out, a
/// master): they're taken all the same, the desk as it is now over them.
#[test]
fn lights_built_ahead_are_taken_with_the_desk_as_it_is_now() {
    let item = lights().item(ItemId(1), TrackId(1), 0.0, 8.0);
    let song = Lit::new();
    let mut desk = Desk::new(256);
    desk.source.offer(desk.source.cook(song.cook(&item), RATE, HZ));
    let hold = playback::PlaybackAction::HoldOverShow { on: true };
    desk.source.set_live(hand(&song, &playback::Live::default(), hold));
    desk.follow(&item);
    assert_eq!((desk.source.offers_taken(), desk.source.builds()), (1, 0));
    while desk.at < start(60) {
        desk.block();
    }
    // The desk alone, nothing on it: as where no item plays (25 s).
    let nothing = predicted(&stage(), &item, 1_000);
    assert_eq!(&desk.state_at(start(59)), nothing.universe(1).unwrap());
    // Let go, the show.
    desk.source.set_live(playback::Live::default());
    while desk.at < start(120) {
        desk.block();
    }
    for k in 80..120 {
        assert_eq!(
            &desk.state_at(start(k)),
            predicted(&stage(), &item, k).universe(1).unwrap(),
            "frame {k}"
        );
    }
}
