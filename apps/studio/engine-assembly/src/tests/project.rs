//! Step 2's proof, through the assembly: a project opened from its neutral
//! description plays through the graph and renders offline to exactly the
//! samples this test works out by hand; edits while playing land on the
//! block the test predicts, with the rendering thread allocating nothing;
//! every processor is metered; and undoing any action gives back the
//! render from before it.

use super::studio_parts;
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use crate::{Config, Engine, EngineAction, EngineError, Output};
use audio_item::AudioItemAction;
use item::{ItemAction, ItemId};
use mixer::MixerAction;
use project::{HistoryAction, Project, ProjectAction};
use time::SampleRate;
use track::{TrackAction, TrackId};
use transport::TransportAction;
use video_item::{VideoItemAction, VideoItemError};

const RATE: u32 = 48_000;
const BLOCK: u32 = 256;

/// Media A: mono, a second long; frame `n` is a value that says where it's from.
fn media_a() -> Vec<Vec<f32>> {
    vec![(0..48_000).map(|n| ((n * 7) % 101) as f32 / 101.0 - 0.5).collect()]
}

/// Media B: stereo, half a second, its sides different.
fn media_b() -> Vec<Vec<f32>> {
    let left = (0..24_000).map(|n| ((n * 13) % 97) as f32 / 97.0 - 0.5).collect();
    let right = (0..24_000).map(|n| 0.25 - ((n * 5) % 89) as f32 / 89.0).collect();
    vec![left, right]
}

/// Two tracks, three items at known offsets, gains and fades. In frames:
/// item 1 on track 1 at 4,800 for 24,000, 2,400 into A, gain 0.8, fading in
/// over 480 and out over 960; item 2 on track 1 at 19,200 for 9,600 (over
/// item 1's end), from A's start; item 3 on track 2 at 12,000 for 14,400,
/// 4,800 into B, fading in over 240. Track 1 at half gain; track 2 at
/// unity, panned halfway right.
const DESCRIPTION: &str = r#"{
  "tracks": [
    {"id": 1, "name": "Ramp", "gain": 0.5},
    {"id": 2, "name": "Stereo", "pan": 0.5}
  ],
  "items": [
    {"id": 1, "track": 1, "kind": "audio", "position": 0.1, "length": 0.5, "offset": 0.05,
     "fade_in": {"seconds": 0.01}, "fade_out": {"seconds": 0.02}, "data": {"source": "Media/a.wav", "gain": 0.8}},
    {"id": 2, "track": 1, "kind": "audio", "position": 0.4, "length": 0.2, "data": {"source": "Media/a.wav"}},
    {"id": 3, "track": 2, "kind": "audio", "position": 0.25, "length": 0.3, "offset": 0.1,
     "fade_in": {"seconds": 0.005}, "data": {"source": "Media/b.wav"}}
  ]
}"#;

/// One item, worked out by hand in frames.
#[derive(Clone, Copy)]
struct Hand {
    start: i64,
    length: i64,
    from: i64,
    fade_in: i64,
    fade_out: i64,
    gain: f64,
    b: bool,
}

const ITEM_1: Hand = Hand {
    start: 4_800,
    length: 24_000,
    from: 2_400,
    fade_in: 480,
    fade_out: 960,
    gain: 0.8,
    b: false,
};
const ITEM_2: Hand = Hand {
    start: 19_200,
    length: 9_600,
    from: 0,
    fade_in: 0,
    fade_out: 0,
    gain: 1.0,
    b: false,
};
const ITEM_3: Hand = Hand {
    start: 12_000,
    length: 14_400,
    from: 4_800,
    fade_in: 240,
    fade_out: 0,
    gain: 1.0,
    b: true,
};
/// Track 1: gain 0.5, centred. Track 2: unity, pan 0.5 (left turned down by half).
const TRACK_1: (f32, f32) = (0.5, 0.5);
const TRACK_2: (f32, f32) = (0.5, 1.0);

/// Frame `t` of a track, both sides, from its items in id order: each
/// sample × (gain × fade level), summed, then × the track's gain per side.
fn track_at(t: i64, items: &[Hand], mix: (f32, f32), a: &[Vec<f32>], b: &[Vec<f32>]) -> (f32, f32) {
    let (mut left, mut right) = (0.0_f32, 0.0_f32);
    for item in items {
        let k = t - item.start;
        if !(0..item.length).contains(&k) {
            continue;
        }
        let mut level = item.gain;
        if k < item.fade_in {
            level *= k as f64 / item.fade_in as f64;
        }
        if item.length - k < item.fade_out {
            level *= (item.length - k) as f64 / item.fade_out as f64;
        }
        let level = level as f32;
        let at = (item.from + k) as usize;
        let (l, r) = if item.b { (b[0][at], b[1][at]) } else { (a[0][at], a[0][at]) };
        left += l * level;
        right += r * level;
    }
    (left * mix.0, right * mix.1)
}

/// The whole render, interleaved, frames `from..until`, worked out by hand.
fn by_hand(from: i64, until: i64, track_1: &[Hand], track_2: &[Hand]) -> Vec<f32> {
    let (a, b) = (media_a(), media_b());
    (from..until)
        .flat_map(|t| {
            let (l1, r1) = track_at(t, track_1, TRACK_1, &a, &b);
            let (l2, r2) = track_at(t, track_2, TRACK_2, &a, &b);
            [l1 + l2, r1 + r2]
        })
        .collect()
}

/// A folder of its own holding the description and its media, removed after.
struct Fixture(PathBuf);

impl Fixture {
    fn new(name: &str) -> Fixture {
        let folder = std::env::temp_dir().join(format!("studio-engine-{name}-{}", std::process::id()));
        std::fs::create_dir_all(folder.join("Media")).unwrap();
        write_wav(&folder.join("Media/a.wav"), &media_a());
        write_wav(&folder.join("Media/b.wav"), &media_b());
        std::fs::write(folder.join("song.json"), DESCRIPTION).unwrap();
        Fixture(folder)
    }

    fn description(&self) -> PathBuf {
        self.0.join("song.json")
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        // Ours, made above; failing to tidy up leaves a few small files.
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn write_wav(path: &Path, channels: &[Vec<f32>]) {
    let spec = hound::WavSpec {
        channels: channels.len() as u16,
        sample_rate: RATE,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create(path, spec).unwrap();
    for n in 0..channels[0].len() {
        for channel in channels {
            writer.write_sample(channel[n]).unwrap();
        }
    }
    writer.finalize().unwrap();
}

/// An offline engine with the fixture open, the metronome off, playing from 0.
fn playing(fixture: &Fixture) -> Engine {
    let engine = studio_parts::start(Config {
        output: Output::Offline,
        block_frames: BLOCK,
        rate: SampleRate::constant(RATE),
        ..Config::default()
    })
    .unwrap();
    engine.open(&fixture.description()).expect("the fixture opens");
    engine
        .execute(EngineAction::Transport(TransportAction::SetMetronome { on: false }))
        .unwrap();
    engine.execute(EngineAction::Transport(TransportAction::Play)).unwrap();
    // Its media in (loaded in the background), as a session is before it plays.
    engine.wait_for_media();
    engine
}

fn render(engine: &Engine, frames: u64) -> Vec<f32> {
    let mut samples = Vec::with_capacity(frames as usize * 2);
    engine.render_into(frames, &mut samples).unwrap();
    samples
}

/// The first frame where two renders differ, for a readable failure.
fn first_difference(got: &[f32], expected: &[f32]) -> Option<(usize, f32, f32)> {
    got.iter()
        .zip(expected)
        .enumerate()
        .find(|(_, (got, expected))| got.to_bits() != expected.to_bits())
        .map(|(n, (got, expected))| (n / 2, *got, *expected))
}

/// (a) Bit-exact at rate 1, at the engine's sample rate.
#[test]
fn a_project_renders_to_exactly_the_samples_worked_out_by_hand() {
    let fixture = Fixture::new("by-hand");
    let engine = playing(&fixture);
    let rendered = render(&engine, 36_000);
    let expected = by_hand(0, 36_000, &[ITEM_1, ITEM_2], &[ITEM_3]);
    assert_eq!(first_difference(&rendered, &expected), None, "(frame, rendered, by hand)");
    assert!(
        rendered.iter().filter(|sample| **sample != 0.0).count() > 40_000,
        "and it isn't silence"
    );
}

/// (c) An item moved between two renders moves on the next block's first
/// frame, and the thread rendering never touches the allocator.
#[test]
fn an_edit_while_playing_lands_on_the_next_block_and_rendering_allocates_nothing() {
    let fixture = Fixture::new("edit");
    let engine = playing(&fixture);
    let mut samples = Vec::with_capacity(2 * 24_000);
    architect::rt::assert_no_alloc(|| engine.render_into(10 * u64::from(BLOCK), &mut samples).unwrap());
    // Item 3 moved from 12,000 to 2,400: already under the playhead at 2,560.
    engine
        .execute(EngineAction::Project(
            ItemAction::MoveItem {
                id: ItemId(3),
                track: TrackId(2),
                position: 0.05,
            }
            .into(),
        ))
        .unwrap();
    architect::rt::assert_no_alloc(|| engine.render_into(24_000 - 10 * u64::from(BLOCK), &mut samples).unwrap());
    let moved = Hand { start: 2_400, ..ITEM_3 };
    let mut expected = by_hand(0, 2_560, &[ITEM_1, ITEM_2], &[ITEM_3]);
    expected.extend(by_hand(2_560, 24_000, &[ITEM_1, ITEM_2], &[moved]));
    assert_eq!(first_difference(&samples, &expected), None, "(frame, rendered, predicted)");
    assert_ne!(samples[2 * 2_560], 0.0, "the moved item sounds from frame 2,560, its 161st");
}

/// (c) again, with the edits coming from another thread as fast as it can
/// send them while this one renders: still no allocation here.
#[test]
fn rendering_allocates_nothing_while_another_thread_edits() {
    let fixture = Fixture::new("edits");
    let engine = Arc::new(playing(&fixture));
    let done = Arc::new(AtomicBool::new(false));
    let started = Arc::new(AtomicBool::new(false));
    let editor = {
        let (engine, done, started) = (engine.clone(), done.clone(), started.clone());
        std::thread::spawn(move || {
            let mut edits = 0;
            while !done.load(Ordering::Relaxed) {
                let position = f64::from(edits % 40) / 100.0;
                engine
                    .execute(EngineAction::Project(
                        ItemAction::MoveItem {
                            id: ItemId(3),
                            track: TrackId(2),
                            position,
                        }
                        .into(),
                    ))
                    .unwrap();
                engine
                    .execute(EngineAction::Project(
                        MixerAction::SetVolume {
                            id: TrackId(1).into(),
                            gain: f64::from(edits % 4) / 4.0,
                        }
                        .into(),
                    ))
                    .unwrap();
                edits += 1;
                started.store(true, Ordering::Relaxed);
            }
            edits
        })
    };
    // Render only once edits are coming: four renders can finish before
    // the first edit lands otherwise. A spin, not a sleep.
    while !started.load(Ordering::Relaxed) {
        std::hint::spin_loop();
    }
    let mut samples = Vec::with_capacity(2 * 96_000);
    architect::rt::assert_no_alloc(|| {
        for _ in 0..4 {
            engine.render_into(24_000, &mut samples).unwrap();
        }
    });
    done.store(true, Ordering::Relaxed);
    assert!(editor.join().unwrap() > 0, "edits happened while it rendered");
}

/// (d) Every processor is in the graph and metered: a player and a fader
/// per track, each timed every block, with the latency it declares.
///
/// Whether any block was *over budget* is a claim about this machine's
/// speed, not the engine's behaviour: the rule that counts one (a block's
/// time against its length at its rate) is tested with given numbers in
/// `tests/graph/meters.rs`, and "none over budget" is the perf run's
/// (`tests/perf.rs`, release profile, PERF.md), never `cargo test`'s.
#[test]
fn every_processor_shows_in_the_meters_timed_every_block_with_its_latency() {
    let fixture = Fixture::new("meters");
    let engine = playing(&fixture);
    render(&engine, 48_000);
    let meters = engine.meters();
    let names: Vec<&str> = meters.iter().map(|meter| meter.name).collect();
    assert_eq!(
        names,
        [
            "graph",
            "transport",
            "metronome",
            // Follows the transport: what's recorded and monitored.
            "recorder",
            "audio items",
            "track fader",
            "strip meter",
            "audio items",
            "track fader",
            // The master's.
            "track fader",
            "outlet",
            // The master's meter, and the second track's.
            "strip meter",
            "strip meter",
            "wake-up lateness"
        ],
        "in the order they run"
    );
    for meter in &meters {
        assert_eq!(
            meter.stats.blocks, 188,
            "{} timed every block of a second (187.5 blocks of 256)",
            meter.name
        );
        assert_eq!(meter.latency_frames, 0, "{} declares no latency", meter.name);
    }
}

/// (e) Undoing any action gives back exactly the render from before it,
/// and every action changed the render (so the test can tell).
#[test]
fn undoing_each_action_restores_the_render_from_before_it() {
    let fixture = Fixture::new("undo");
    let engine = playing(&fixture);
    let from_the_start = |engine: &Engine| {
        engine
            .execute(EngineAction::Transport(TransportAction::Seek { seconds: 0.0 }))
            .unwrap();
        render(engine, 30_000)
    };
    let project = |action: ProjectAction| EngineAction::Project(action);
    let actions = [
        project(
            ItemAction::MoveItem {
                id: ItemId(1),
                track: TrackId(2),
                position: 0.2,
            }
            .into(),
        ),
        project(
            ItemAction::TrimItem {
                id: ItemId(1),
                start: 0.15,
                end: 0.5,
            }
            .into(),
        ),
        project(
            ItemAction::SetFades {
                id: ItemId(3),
                fade_in: 0.1,
                fade_out: 0.1,
            }
            .into(),
        ),
        project(
            ItemAction::SetItemMute {
                id: ItemId(2),
                muted: true,
            }
            .into(),
        ),
        project(ItemAction::SetRate { id: ItemId(2), rate: 2.0 }.into()),
        project(ItemAction::RemoveItem { id: ItemId(3) }.into()),
        project(
            MixerAction::SetVolume {
                id: TrackId(1).into(),
                gain: 0.25,
            }
            .into(),
        ),
        project(
            MixerAction::SetPan {
                id: TrackId(2).into(),
                pan: -1.0,
            }
            .into(),
        ),
        project(
            MixerAction::SetMute {
                id: TrackId(2).into(),
                muted: true,
            }
            .into(),
        ),
        project(
            MixerAction::SetSolo {
                id: TrackId(2),
                soloed: true,
            }
            .into(),
        ),
        project(TrackAction::RemoveTrack { id: TrackId(1) }.into()),
        EngineAction::AudioItem(AudioItemAction::SetItemGain { id: ItemId(3), gain: 2.0 }),
        EngineAction::AudioItem(AudioItemAction::SetChannelMode {
            id: ItemId(3),
            channels: audio_item::ChannelMode::Right,
        }),
        EngineAction::AudioItem(AudioItemAction::SetSource {
            id: ItemId(2),
            source: "Media/b.wav".into(),
        }),
    ];
    let before = from_the_start(&engine);
    // A split changes the items and not the sound: it nulls, and undoes.
    engine
        .execute(project(
            ItemAction::SplitItem {
                id: ItemId(1),
                at: 0.3,
                new_id: ItemId(9),
            }
            .into(),
        ))
        .unwrap();
    assert_eq!(engine.project.state().items.all().len(), 4);
    assert_eq!(
        first_difference(&from_the_start(&engine), &before),
        None,
        "a split item plays what it did whole"
    );
    engine
        .execute(EngineAction::Project(ProjectAction::History(HistoryAction::Undo)))
        .unwrap();
    assert_eq!(engine.project.state().items.all().len(), 3);
    for action in actions {
        engine.execute(action.clone()).unwrap_or_else(|why| panic!("{action:?}: {why}"));
        assert_ne!(from_the_start(&engine), before, "{action:?} changed what plays");
        engine
            .execute(EngineAction::Project(ProjectAction::History(HistoryAction::Undo)))
            .unwrap();
        assert_eq!(first_difference(&from_the_start(&engine), &before), None, "undoing {action:?}");
    }
}

/// The assembly test the plan's weakness 3 asks for: every kind of item the
/// engine knows has a document part and a player, its player makes the
/// outputs it declares, and the graph has somewhere for each.
///
/// Registered: audio, MIDI, lighting and video (its player decoding through
/// the system's decoder: AVFoundation on macOS, none yet elsewhere).
#[test]
fn every_kind_of_item_has_all_its_parts() {
    let engine = studio_parts::start(Config {
        output: Output::Offline,
        ..Config::default()
    })
    .unwrap();
    let kinds = crate::kinds(&engine.media, engine.config.rate, engine.video().as_deref());
    assert_eq!(kinds.missing_parts(), Vec::<String>::new());
    for kind in [audio_item::KIND, midi_item::KIND, lighting_item::KIND, video_item::KIND] {
        assert!(
            kinds.document(kind).is_some() && kinds.players().any(|player| player.kind() == kind),
            "{kind}"
        );
    }
    for player in kinds.players() {
        for port in player.outputs() {
            assert!(
                project_graph::Destination::of(port.kind).is_some(),
                "the {} kind's `{}` carries {}, which the graph has nowhere for",
                player.kind(),
                port.name,
                port.kind.name()
            );
        }
    }
}

/// Video items are stored, edited and undone like any item, and a picture
/// and its sound move together whichever of the two is moved.
#[test]
fn a_picture_and_its_sound_move_together_and_undo_as_one() {
    let engine = studio_parts::start(Config {
        output: Output::Offline,
        ..Config::default()
    })
    .unwrap();
    let picture = video_item::VideoItem {
        audio: Some(ItemId(2)),
        ..video_item::VideoItem::new("Media/take.mov")
    };
    let actions = vec![
        TrackAction::AddTrack {
            track: track::Track::new(TrackId(1), "Picture"),
        }
        .into(),
        TrackAction::AddTrack {
            track: track::Track::new(TrackId(2), "Sound"),
        }
        .into(),
        ItemAction::AddItem {
            item: picture.item(ItemId(1), TrackId(1), 1.0, 2.0),
        }
        .into(),
        ItemAction::AddItem {
            item: audio_item::AudioItem::new("Media/take.wav").item(ItemId(2), TrackId(2), 1.0, 2.0),
        }
        .into(),
    ];
    engine.project.execute_all(actions).unwrap();
    let at = || {
        let items = engine.project.state().items;
        (items.get(ItemId(1)).unwrap().position, items.get(ItemId(2)).unwrap().position)
    };
    let move_video = VideoItemAction::MoveVideo {
        id: ItemId(1),
        track: TrackId(1),
        position: 3.0,
    };
    engine.execute(EngineAction::VideoItem(move_video)).unwrap();
    assert_eq!(at(), (3.0, 3.0));
    let move_sound = ItemAction::MoveItem {
        id: ItemId(2),
        track: TrackId(2),
        position: 5.0,
    };
    engine.execute(EngineAction::Project(move_sound.into())).unwrap();
    assert_eq!(at(), (5.0, 5.0), "moving the sound moves the picture");
    engine
        .execute(EngineAction::Project(ProjectAction::History(HistoryAction::Undo)))
        .unwrap();
    assert_eq!(at(), (3.0, 3.0), "one undo takes both back");
    let refused = engine.execute(EngineAction::VideoItem(VideoItemAction::SetOpacity {
        id: ItemId(1),
        opacity: 2.0,
    }));
    assert_eq!(
        refused,
        Err(EngineError::VideoItem(VideoItemError::OpacityOutOfRange { opacity: 2.0 }))
    );
}

#[test]
fn opening_a_file_that_isnt_a_project_is_refused_and_changes_nothing() {
    let fixture = Fixture::new("refused");
    let engine = playing(&fixture);
    let before = engine.project.state();
    std::fs::write(fixture.0.join("broken.json"), "{not json").unwrap();
    assert!(engine.open(&fixture.0.join("broken.json")).is_err());
    assert!(engine.open(&fixture.0.join("missing.json")).is_err());
    assert_eq!(engine.project.state(), before);
    // Opening another replaces the project as one step: one undo takes it back.
    // (Opening the same one again stores nothing: the diff is empty.)
    let other = fixture.0.join("other.json");
    std::fs::write(&other, r#"{"tracks": [{"id": 7, "name": "Only"}]}"#).unwrap();
    engine.open(&other).unwrap();
    assert_eq!(engine.project.state().tracks.len(), 1);
    engine
        .execute(EngineAction::Project(ProjectAction::History(HistoryAction::Undo)))
        .unwrap();
    assert_eq!(engine.project.state(), before, "the second open is taken back, back to the first");
}

#[test]
fn every_action_is_in_the_schema_once() {
    let schema = serde_json::to_string(&crate::action_schema()).unwrap();
    for name in [
        "play",
        "set_metronome",
        "add_track",
        "set_solo",
        "add_item",
        "split_item",
        "undo",
        "set_item_gain",
        "set_channel_mode",
        "move_video",
        "split_video",
        "set_crop",
        "link_audio",
        "slip_item",
    ] {
        assert_eq!(schema.matches(&format!("\"const\":\"{name}\"")).count(), 1, "{name}");
    }
}

/// Folders sum: a track inside a folder goes through the folder's fader
/// (its volume and mute apply to the sum), and with its parent send off
/// it goes nowhere (sends aren't played yet). The old engine's `share`.
#[test]
fn a_folder_s_fader_applies_to_what_is_inside_it_and_a_parent_send_off_is_silent() {
    let fixture = Fixture::new("folders");
    let engine = playing(&fixture);
    let run = |actions: Vec<ProjectAction>| {
        engine.project.execute_all(actions).expect("allowed");
        engine
            .execute(EngineAction::Transport(TransportAction::Seek { seconds: 0.0 }))
            .unwrap();
        render(&engine, 28_800)
    };
    // Track 2 on its own, with track 1's items gone.
    let alone = run(vec![
        ItemAction::RemoveItem { id: ItemId(1) }.into(),
        ItemAction::RemoveItem { id: ItemId(2) }.into(),
    ]);
    assert!(alone.iter().any(|sample| *sample != 0.0), "it plays");
    // Inside track 1, which is at half gain: half as loud, exactly.
    let inside = run(vec![
        TrackAction::MoveTrack {
            id: TrackId(2),
            to: 1,
            parent: Some(TrackId(1)),
        }
        .into(),
    ]);
    let halved: Vec<f32> = alone.iter().map(|sample| sample * 0.5).collect();
    assert_eq!(first_difference(&inside, &halved), None, "through the folder's fader");
    // The folder muted mutes what's inside it.
    let muted = run(vec![
        MixerAction::SetMute {
            id: TrackId(1).into(),
            muted: true,
        }
        .into(),
    ]);
    assert!(muted.iter().all(|sample| *sample == 0.0));
    // Unmuted, but track 2's parent send off: it goes nowhere.
    let off = run(vec![
        MixerAction::SetMute {
            id: TrackId(1).into(),
            muted: false,
        }
        .into(),
        routing::RoutingAction::SetParentSend {
            track: TrackId(2),
            on: false,
        }
        .into(),
    ]);
    assert!(off.iter().all(|sample| *sample == 0.0));
    // The master's fader applies to everything.
    let master = run(vec![
        routing::RoutingAction::SetParentSend {
            track: TrackId(2),
            on: true,
        }
        .into(),
        MixerAction::SetVolume {
            id: mixer::StripId::MASTER,
            gain: 0.5,
        }
        .into(),
    ]);
    let quartered: Vec<f32> = alone.iter().map(|sample| sample * 0.25).collect();
    assert_eq!(first_difference(&master, &quartered), None);
}

/// A comp across two lanes plays each lane where the comp says, the two
/// crossfading at the join (`audio_item::comp`), to the sample; then one
/// lane chosen throughout plays that lane's item whole.
#[test]
fn a_two_lane_comp_renders_to_hand_worked_samples() {
    use comping::{Area, CompId, CompingAction as C, Lane, LaneId};
    use project::lanes::{LaneAction, Owner};
    let fixture = Fixture::new("comp");
    let engine = playing(&fixture);
    let on = |action| {
        ProjectAction::Lanes(LaneAction {
            owner: Owner::Track(TrackId(1)),
            action,
        })
    };
    let item = |id: u64, lane: u64, source: &str| -> ProjectAction {
        let mut item = item::Item::new(ItemId(id), TrackId(1), "audio", 0.1, 0.4);
        item.lane = Some(LaneId(lane));
        item.data.insert("source".into(), item::KindValue::Text(source.into()));
        ItemAction::AddItem { item }.into()
    };
    let run = |actions: Vec<ProjectAction>| {
        engine.project.execute_all(actions).expect("allowed");
        engine
            .execute(EngineAction::Transport(TransportAction::Seek { seconds: 0.0 }))
            .unwrap();
        render(&engine, 28_800)
    };
    let comped = run(vec![
        ItemAction::RemoveItem { id: ItemId(1) }.into(),
        ItemAction::RemoveItem { id: ItemId(2) }.into(),
        ItemAction::RemoveItem { id: ItemId(3) }.into(),
        on(C::AddLane {
            lane: Lane::new(LaneId(1), "Take 1"),
            at: None,
        }),
        on(C::AddLane {
            lane: Lane::new(LaneId(2), "Take 2"),
            at: None,
        }),
        item(11, 1, "Media/a.wav"),
        item(12, 2, "Media/b.wav"),
        on(C::CreateComp {
            id: CompId(1),
            name: "C1".into(),
        }),
        on(C::AddCompArea {
            comp: CompId(1),
            area: Area {
                fade_out: 0.01,
                ..Area::new(0.1, 0.3, LaneId(1))
            },
        }),
        on(C::AddCompArea {
            comp: CompId(1),
            area: Area {
                fade_in: 0.01,
                ..Area::new(0.3, 0.5, LaneId(2))
            },
        }),
    ]);
    // In frames: lane 1's item from 4,800 to 14,640 (half the 480-frame
    // crossfade past the join at 14,400), fading out over its last 480;
    // lane 2's from 14,160, 9,360 frames into B, fading in over 480.
    let first = Hand {
        start: 4_800,
        length: 9_840,
        from: 0,
        fade_in: 0,
        fade_out: 480,
        gain: 1.0,
        b: false,
    };
    let second = Hand {
        start: 14_160,
        length: 9_840,
        from: 9_360,
        fade_in: 480,
        fade_out: 0,
        gain: 1.0,
        b: true,
    };
    let expected = by_hand(0, 28_800, &[first, second], &[]);
    assert_eq!(first_difference(&comped, &expected), None);
    // Lane 2 chosen throughout: its item, whole.
    let lane_two = run(vec![on(C::PlayLane { lane: LaneId(2) })]);
    let whole = Hand {
        start: 4_800,
        length: 19_200,
        from: 0,
        fade_in: 0,
        fade_out: 0,
        gain: 1.0,
        b: true,
    };
    assert_eq!(first_difference(&lane_two, &by_hand(0, 28_800, &[whole], &[])), None);
    // The comp flattened onto a lane of its own, as `command.flatten_comp`
    // does it, and that lane played: the comp's samples, every one.
    engine
        .project
        .execute(on(C::SetActiveComp { id: Some(CompId(1)) }))
        .expect("chosen again");
    let state = engine.project.state();
    let comping = state.comping(Owner::Track(TrackId(1)));
    let mut id = 20;
    let next = || {
        id += 1;
        ItemId(id)
    };
    let flat = audio_item::comp::flatten(state.items.on(TrackId(1)), &comping, |_| None, LaneId(3), next);
    let mut flattened = vec![on(C::AddLane {
        lane: Lane::new(LaneId(3), "C1"),
        at: None,
    })];
    flattened.extend(flat.into_iter().map(|item| ItemAction::AddItem { item }.into()));
    flattened.push(on(C::PlayLane { lane: LaneId(3) }));
    assert_eq!(first_difference(&run(flattened), &comped), None, "a null against the comp");
}

#[test]
fn a_headless_rename_and_its_colour_undo_as_one_step() {
    let engine = studio_parts::start(Config {
        output: Output::Offline,
        ..Config::default()
    })
    .unwrap();
    let id = TrackId(7);
    let run = |action| {
        engine
            .run(actions::Request {
                by: session::Author::LOCAL,
                action,
            })
            .unwrap()
    };
    run(TrackAction::AddTrack {
        track: track::Track::new(id, "Track 7"),
    }
    .into());
    let before = engine.project.state();
    assert_eq!(before.mixer.look(id).color, None);
    run(TrackAction::RenameTrack { id, name: "Drums".into() }.into());
    let after = engine.project.state();
    assert!(after.mixer.look(id).color.is_some());
    run(HistoryAction::Undo.into());
    assert_eq!(engine.project.state(), before);
    run(HistoryAction::Redo.into());
    assert_eq!(engine.project.state(), after);
}

/// Asked for one at a time or several at once: no two tracks in a folder
/// end up called the same, and undo takes the numbered one out whole.
#[test]
fn a_track_added_beside_one_of_its_name_is_numbered() {
    let engine = studio_parts::start(Config {
        output: Output::Offline,
        ..Config::default()
    })
    .unwrap();
    let by = session::Author::LOCAL;
    let add = |id| {
        actions::Action::from(TrackAction::AddTrack {
            track: track::Track::new(TrackId(id), "Drum samples"),
        })
    };
    let names = || {
        let song = engine.project.state();
        song.tracks.all().iter().map(|track| track.name.clone()).collect::<Vec<_>>()
    };
    assert_eq!(engine.run(actions::Request { by, action: add(1) }).unwrap(), None);
    assert_eq!(
        engine.run(actions::Request { by, action: add(2) }).unwrap(),
        Some(serde_json::json!({ "id": 2, "name": "Drum samples 2" })),
        "whoever added it is told"
    );
    assert_eq!(names(), ["Drum samples", "Drum samples 2"]);
    engine
        .run_batch(actions::Batch {
            by,
            actions: vec![add(3), add(4)],
            if_revision: None,
            label: None,
        })
        .unwrap();
    assert_eq!(names(), ["Drum samples", "Drum samples 2", "Drum samples 3", "Drum samples 4"]);
    let undo = HistoryAction::Undo.into();
    engine.run(actions::Request { by, action: undo }).unwrap();
    assert_eq!(names(), ["Drum samples", "Drum samples 2"]);
}
