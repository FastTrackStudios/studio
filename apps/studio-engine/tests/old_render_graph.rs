//! Old Studio's render graph tests (16; `schedule.rs`' one moved to graph-engine), ported: `6985ad98f`
//! `crates/studio-engine/daw/standalone/src/audio_engine/render/`
//! `graph.rs` (7: `key_tests` 1, `tests` 6), `part.rs` (5),
//! `snapshot.rs` (2), `schedule.rs` (1) and `print.rs` (1). The routing
//! graph's analysis (solo, keys, depths), the render-ahead split's feed,
//! the snapshot a render reads, the parallel scheduler's cells, and the
//! fingerprint that says when what was rendered is stale.
//!
//! What changed in the port, said once:
//! - **Solo** is `mixer`'s rule now (`Mixer::passes`, `mixer/src/solo.rs`,
//!   ported from `solo_mask`; its unit tests are the old ones on its
//!   private `mask`). Here each old test runs on a project: the old
//!   indices are tracks 1 up, the old parent list their folders, the old
//!   sends real sends, and the answer is `project.mixer.passes`. A muted
//!   send is a muted send (old: the list cleared by hand, "filtered by
//!   solo_pass").
//! - **A key** (old `with_keys`: a send into a passing track's sidechain
//!   feeds it, unheard) is a send into the track's channels 3 and 4.
//! - **The snapshot** (old `RenderSnapshot`, `TempoMap::from_state`) has no
//!   counterpart: what it held is read from the project. Whether a track
//!   hears its input is whether the graph has its input node
//!   (`project_graph::hears_audio_live`); the tempo is the project's
//!   `tempo_map::TempoMap`.
//! - **The fingerprint** (old `print.rs`, `ahead_print`) was render-ahead's
//!   staleness check. What the new engine keys what it rendered on is the
//!   render service's song key (`render::SongNow::key`): a listen of
//!   nothing changed is replayed, one after a change is rendered. The old
//!   test's five checks are made on that key through the engine.
//! - **Depths and the cells** are rendering on several threads': a
//!   track's depth is `graph_engine::depths_of`'s rule (the graph's nodes
//!   are run side by side on it), and the cells' promise is tested in
//!   graph-engine (`tests/workers.rs`).
//! - **The feed and the live set** are `render-ahead-player`'s (`Feed`,
//!   `live_set`, `Side`), old `part.rs` ported whole.

mod studio_parts;
use std::collections::BTreeSet;

use mixer::{Input, Monitoring, Pass, Strip};
use project::{Parts, Project, ProjectAction, ProjectState, TrackEntry};
use render::{Answered, Listen, Listening, Point, Span};
use routing::{Channels, Destination, Send, SendId};
use studio_engine::{Config, Engine, Output};
use tempo_map::{TempoMap, TempoPoint, TimeSignature};
use time::{Beats, Seconds};
use track::{Track, TrackId};

/// Old index `i` as a track.
fn id(i: usize) -> TrackId {
    TrackId(i as u64 + 1)
}

/// A project of `parents.len()` tracks: track `i`'s folder `parents[i]`,
/// its sends to `sends[i]`, its keys (sends into channels 3 and 4) to
/// `keys[i]`, the ones in `muted` muted sends; `soloed` soloed.
fn project(parents: &[Option<usize>], sends: &[Vec<usize>], keys: &[Vec<usize>], muted: &[usize], soloed: &[usize]) -> ProjectState {
    let tracks = parents
        .iter()
        .enumerate()
        .map(|(i, parent)| TrackEntry {
            strip: Strip {
                soloed: soloed.contains(&i),
                ..Strip::default()
            },
            ..TrackEntry::from(Track {
                parent: parent.map(id),
                ..Track::new(id(i), format!("track {i}"))
            })
        })
        .collect();
    let mut all = Vec::new();
    for (from, tos) in sends.iter().enumerate() {
        for &to in tos {
            all.push(Send {
                muted: muted.contains(&from),
                ..Send::to_track(SendId(all.len() as u64 + 1), id(from), id(to))
            });
        }
    }
    for (from, tos) in keys.iter().enumerate() {
        for &to in tos {
            all.push(Send::new(
                SendId(all.len() as u64 + 1),
                id(from),
                Destination::Track {
                    track: id(to),
                    channels: Channels { start: 2, count: 2 },
                },
            ));
        }
    }
    ProjectState::from(Parts {
        tracks,
        sends: all,
        ..Parts::default()
    })
}

/// What each track does, with these soloed.
fn passes(parents: &[Option<usize>], sends: &[Vec<usize>], keys: &[Vec<usize>], soloed: &[usize]) -> Vec<Pass> {
    let project = project(parents, sends, keys, &[], soloed);
    project
        .mixer
        .passes(&project.tracks, &project.routing)
        .expect("something is soloed")
}

fn having(mask: &[Pass], pass: Pass) -> Vec<usize> {
    (0..mask.len()).filter(|&i| mask[i] == pass).collect()
}

// ── graph.rs ────────────────────────────────────────────────────────────

/// Old `a_key_feeds_what_it_keys`: 0 Kick (folder), 1 In (in Kick), 2 a
/// Trig folder, 3 T1 Trig (in 2), 2 keying Kick; 4 a stranger. Soloing In
/// passes Kick (its folder): the trigger folder feeds it and the trigger in
/// it sums into the folder; not the stranger. With Kick not passing
/// (the stranger soloed), nothing keys. (`mixer`'s solo rule, `with_keys`.)
#[test]
fn a_key_feeds_what_it_keys() {
    use Pass::{Feed, Off, On};
    let parents = [None, Some(0), None, Some(2), None];
    let none = vec![Vec::new(); 5];
    let keys = [vec![], vec![], vec![0], vec![], vec![]];
    assert_eq!(passes(&parents, &none, &keys, &[1]), [On, On, Feed, On, Off]);
    assert_eq!(passes(&parents, &none, &keys, &[4]), [Off, Off, Off, Off, On]);
}

/// Old `a_track_is_one_deeper_than_the_deepest_track_feeding_it`: over
/// [`live_bus`] in the topological order 1, 2, 4, 0, 3, 5, 6, 7, each
/// track's depth (0 for one nothing feeds, else one past the deepest
/// track feeding it: a child into its folder, a send's source) is
/// `[1, 0, 0, 1, 0, 1, 1, 2]`. The tracks of one depth were rendered side
/// by side; the new engine's nodes are, on `graph_engine::depths_of`'s
/// depths, the rule run here on the old tracks.
#[test]
fn a_track_is_one_deeper_than_the_deepest_track_feeding_it() {
    let (parents, sends) = live_bus();
    // What feeds a track: its children, and the tracks sending to it.
    let fed = |track: usize| -> Vec<usize> {
        let children = (0..parents.len()).filter(|child| parents[*child] == Some(track));
        let senders = (0..sends.len()).filter(|from| sends[*from].contains(&track));
        children.chain(senders).collect()
    };
    let order = [1, 2, 4, 0, 3, 5, 6, 7];
    let depths = graph_engine::depths_of(order.iter().map(|track| (*track, fed(*track))));
    let mut by_track = vec![0; parents.len()];
    for (track, depth) in order.into_iter().zip(depths) {
        by_track[track] = depth;
    }
    assert_eq!(by_track, [1, 0, 0, 1, 0, 1, 1, 2]);
}

/// The live-bus shape: stems inside instrument folders with their parent
/// send off, reaching the mix only through a send to a bus in a separate
/// BUSES folder.
///
/// 0 Drums (folder)   1 Kick -> 5   2 Snare -> 5
/// 3 Bass  (folder)   4 Bass -> 6
/// 7 BUSES (folder)   5 Drum bus    6 Bass bus
///
/// (The old shape didn't turn the parent sends off either: solo follows
/// folders whatever their parent send.)
fn live_bus() -> (Vec<Option<usize>>, Vec<Vec<usize>>) {
    let parents = vec![None, Some(0), Some(0), None, Some(3), Some(7), Some(7), None];
    let sends = vec![vec![], vec![5], vec![5], vec![], vec![6], vec![], vec![], vec![]];
    (parents, sends)
}

fn solo(which: &[usize]) -> Vec<Pass> {
    let (parents, sends) = live_bus();
    passes(&parents, &sends, &vec![Vec::new(); parents.len()], which)
}

#[test]
fn a_soloed_stem_reaches_master_through_its_send() {
    // Kick, its folder, the drum bus and the BUSES folder, and NOT the
    // snare that shares the bus.
    assert_eq!(having(&solo(&[1]), Pass::On), vec![0, 1, 5, 7]);
    assert!(having(&solo(&[1]), Pass::Feed).is_empty());
}

#[test]
fn a_soloed_folder_plays_its_stems_through_their_buses() {
    assert_eq!(having(&solo(&[0]), Pass::On), vec![0, 1, 2, 5, 7]);
}

#[test]
fn a_soloed_bus_hears_what_feeds_it_and_only_through_itself() {
    // Drum bus: the kick and snare feed it, into it only; the bus and its
    // folder play; their own folder, and the bass, do not.
    let mask = solo(&[5]);
    assert_eq!(having(&mask, Pass::On), vec![5, 7]);
    assert_eq!(having(&mask, Pass::Feed), vec![1, 2]);
    assert_eq!(mask[0], Pass::Off);
}

/// The kick's Sub, soloed: the kick's Sum (0's child 1, mics 2 and 3 in
/// it) feeds the Sub (4, in Kick 0); the Sum feeds it only, not Kick beside
/// the Sub, and its mics still sum into it.
#[test]
fn a_soloed_sub_hears_its_feed_and_nothing_beside() {
    let parents = [None, Some(0), Some(1), Some(1), Some(0)];
    let sends = [vec![], vec![4], vec![], vec![], vec![]];
    let mask = passes(&parents, &sends, &vec![Vec::new(); 5], &[4]);
    assert_eq!(mask, [Pass::On, Pass::Feed, Pass::On, Pass::On, Pass::On]);
}

#[test]
fn a_muted_send_is_not_a_route() {
    let (parents, sends) = live_bus();
    let project = project(&parents, &sends, &[], &[1], &[1]);
    let mask = project.mixer.passes(&project.tracks, &project.routing).unwrap();
    assert_eq!(having(&mask, Pass::On), vec![0, 1]);
}

// ── part.rs: the render-ahead feed ──────────────────────────────────────
//
// On `render_ahead_player::Feed` (old `part.rs`' `Feed`, ported whole: the
// master, each live track's bus and sidechain lane, peaks by the grain).

/// A feed of `frames` frames, its master `master`, and a bus of track
/// `bus.0` at `bus.1`; of live set 7, three tracks.
fn feed(frames: usize, master: f32, bus: Option<(usize, f32)>) -> render_ahead_player::Feed {
    let mut f = render_ahead_player::Feed::default();
    f.reset(frames, 7, 3);
    f.master.fill(master);
    if let Some((track, value)) = bus {
        f.give_lane(track, &vec![value; frames * 2], false);
    }
    f
}

/// Old `a_fade_is_linear_between_the_two`: a feed of 4 frames, its master
/// 3.0, faded in over an old one (master 1.0, a bus of track 2 at 4.0) by
/// `k / 4`: all old at the start, half each at the middle; the bus only the
/// old one had fades out against silence.
#[test]
fn a_fade_is_linear_between_the_two() {
    let old = feed(4, 1.0, Some((2, 4.0)));
    let mut new = feed(4, 3.0, None);
    new.fade_from(0, &old, 0, 4, |k| k as f32 / 4.0);
    assert_eq!(new.master[..2], [1.0, 1.0], "all old at the start");
    assert_eq!(new.master[4..6], [2.0, 2.0], "half each at the middle");
    assert_eq!(new.buses.len(), 1);
    assert_eq!(new.buses[0].samples[4], 2.0, "half the old bus");
}

/// Old `a_window_across_two_feeds_is_both_in_order`: a live block of 3
/// frames taking frame 3 of one 4-frame feed (master 1.0) and frames 0 and
/// 1 of the next (master 2.0, a bus of track 2 at 5.0).
#[test]
fn a_window_across_two_feeds_is_both_in_order() {
    let (a, b) = (feed(4, 1.0, None), feed(4, 2.0, Some((2, 5.0))));
    let mut w = render_ahead_player::Feed::default();
    w.reset(0, 7, 3);
    w.append(&a, 3, 1);
    w.append(&b, 0, 2);
    assert_eq!(w.frames(), 3);
    assert_eq!(w.master, vec![1.0, 1.0, 2.0, 2.0, 2.0, 2.0]);
    assert_eq!(w.buses.len(), 1);
    assert_eq!(w.buses[0].samples, vec![0.0, 0.0, 5.0, 5.0, 5.0, 5.0]);
}

/// Old `a_window_meters_its_own_frames`: a 512-frame feed whose track 1
/// peaks 0.9 at frame 450 (0.1 elsewhere): a window of frames 0 to 128
/// meters (0.1, 0.1), track 0 unmetered; frames 384 to 512, (0.9, 0.1).
#[test]
fn a_window_meters_its_own_frames() {
    let mut chunk = render_ahead_player::Feed::default();
    chunk.reset(512, 7, 2);
    let mut post = vec![0.1; 512 * 2];
    post[450 * 2] = 0.9;
    chunk.meter(1, &post);
    assert_eq!(chunk.peaks[1], Some((0.9, 0.1)), "the chunk's own peak");
    let mut w = render_ahead_player::Feed::default();
    w.reset(0, 7, 2);
    w.append(&chunk, 0, 128);
    assert_eq!(w.peaks[1], Some((0.1, 0.1)), "not yet");
    assert_eq!(w.peaks[0], None, "not metered");
    w.clear_window();
    w.append(&chunk, 384, 128);
    assert_eq!(w.peaks[1], Some((0.9, 0.1)), "as its frames play");
}

/// Old `silence_pads_every_lane`: a 1-frame feed (master 1.0, a bus at
/// 3.0) with 2 frames of silence after it.
#[test]
fn silence_pads_every_lane() {
    let mut w = feed(1, 1.0, Some((0, 3.0)));
    w.append_silence(2);
    assert_eq!(w.master, vec![1.0, 1.0, 0.0, 0.0, 0.0, 0.0]);
    assert_eq!(w.buses[0].samples.len(), 6);
}

/// Old `a_part_covers_its_side_of_the_live_set`: with track 0 live and
/// track 1 not, a whole render runs both, an ahead part only track 1, a
/// live part only track 0. (And the live set itself, old `live_set`: a
/// live track's folder and what it sends to are live; over the live-bus
/// shape, Kick live makes its folder, the drum bus and BUSES live.)
#[test]
fn a_part_covers_its_side_of_the_live_set() {
    use render_ahead_player::Side;
    let live = [true, false];
    assert!(Side::Whole.covers(&live, 0) && Side::Whole.covers(&live, 1));
    assert!(!Side::Ahead.covers(&live, 0) && Side::Ahead.covers(&live, 1));
    assert!(Side::Live.covers(&live, 0) && !Side::Live.covers(&live, 1));

    let (parents, sends) = live_bus();
    let routed: Vec<render_ahead_player::Routed> = parents
        .iter()
        .zip(&sends)
        .enumerate()
        .map(|(place, (parent, sends))| render_ahead_player::Routed {
            parent: *parent,
            parent_send: true,
            sends: sends.clone(),
            plays_live: place == 1,
        })
        .collect();
    let set = render_ahead_player::live_set(&routed);
    let live: Vec<usize> = (0..set.len()).filter(|t| set[*t]).collect();
    assert_eq!(live, vec![0, 1, 5, 7], "Kick, its folder, the drum bus, BUSES");
}

// ── snapshot.rs ─────────────────────────────────────────────────────────

/// Old `a_track_hears_its_input_only_armed_and_monitoring`: one track
/// recording from input 1. A record input alone isn't monitoring (a
/// project naming input 1 on every track fed the microphone through all of
/// them); armed with monitoring off, it isn't heard; armed and monitoring
/// on, or on auto (old `NotWhenPlaying`), it hears input 1. Here: whether
/// the graph has its input node, on input 1.
#[test]
fn a_track_hears_its_input_only_armed_and_monitoring() {
    let hears = |armed, monitoring| {
        let project = ProjectState::from(Parts {
            tracks: vec![TrackEntry {
                strip: Strip {
                    armed,
                    monitoring,
                    input: Some(Input::Audio { channel: 0 }),
                    ..Strip::default()
                },
                ..TrackEntry::from(Track::new(TrackId(1), "Vocal"))
            }],
            ..Parts::default()
        });
        project_graph::hears_audio_live(&project, TrackId(1)).then(|| match project.mixer.strip(TrackId(1)).input {
            Some(Input::Audio { channel }) => channel,
            other => panic!("{other:?}"),
        })
    };
    assert_eq!(
        hears(false, Monitoring::On),
        None,
        "a record input alone is not monitoring: a project naming input 1 on every track fed the microphone through all of them"
    );
    assert_eq!(hears(true, Monitoring::Off), None);
    assert_eq!(hears(true, Monitoring::On), Some(0));
    assert_eq!(hears(true, Monitoring::Auto), Some(0));
}

/// Old `a_step_takes_the_tempo_of_the_last_point_at_its_moment`: a step
/// from 160 to 116 at 288 s, written as two points there (the tempo it
/// leaves, the tempo it takes), as a Live set brings its steps: at 300 s
/// it's 116, not the 160 it left; 768 beats at 160, then 60 more seconds
/// are 116 beats.
#[test]
fn a_step_takes_the_tempo_of_the_last_point_at_its_moment() {
    let map = TempoMap::from_points(
        120.0,
        TimeSignature::COMMON,
        [(0.0, 160.0), (288.0, 160.0), (288.0, 116.0)]
            .into_iter()
            .map(|(at, bpm)| TempoPoint::new(at, bpm)),
    );
    assert!((map.tempo_at(Seconds(300.0)) - 116.0).abs() < 1e-9, "not the 160 it left");
    let Beats(beats) = map.beats_at(Seconds(348.0));
    assert!((beats - (768.0 + 116.0)).abs() < 1e-9, "{beats}");
}

// ── schedule.rs ─────────────────────────────────────────────────────────

// Old `cells_hand_out_one_index_each`: the parallel scheduler's `Cells`
// (per-index access to one buffer from several threads, each index reached
// by one thread at a time): over [1, 2, 3], index 1 plus 10 reads 12, and
// it holds 3. An internal of the scheduler; what it protected, each
// processor's buffers reached by one thread at a time, is graph-engine's
// now, and tested there: `graph-engine/tests/workers.rs`,
// `each_processor_runs_once_a_block_on_one_thread_at_a_time` (and the
// pool's `every_step_of_every_job_runs_once`).

// ── print.rs ────────────────────────────────────────────────────────────

const RATE: u32 = 48_000;

/// A song of `tracks` tracks, each holding a second of a quiet tone.
fn song(dir: &std::path::Path, tracks: &[&str]) -> Engine {
    let engine = studio_parts::start(Config {
        output: Output::Offline,
        block_frames: 480,
        ..Config::default()
    })
    .expect("the offline output always opens");
    let path = dir.join("tone.wav");
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: RATE,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create(&path, spec).unwrap();
    for n in 0..RATE {
        writer.write_sample((n as f32 * 0.05).sin() * 0.1).unwrap();
    }
    writer.finalize().unwrap();
    for (n, name) in tracks.iter().enumerate() {
        let id = TrackId(n as u64 + 1);
        let item = audio_item::AudioItem::new(path.display().to_string()).item(item::ItemId(n as u64 + 1), id, 0.0, 1.0);
        engine
            .project
            .execute_all(vec![
                track::TrackAction::AddTrack {
                    track: Track::new(id, *name),
                }
                .into(),
                item::ItemAction::AddItem { item }.into(),
            ])
            .unwrap();
    }
    engine
}

/// How a listen of track 1 over half a second was answered.
fn answered(engine: &Engine) -> Answered {
    engine
        .listening
        .listen(Listen {
            points: vec![Point::post_fader(TrackId(1))],
            span: Span::new(0.0, 0.5),
            solo: BTreeSet::new(),
            fresh: false,
            exact: true,
            bands: render::Bands::default(),
        })
        .unwrap()
        .rendered
        .answered
}

fn volume(engine: &Engine, gain: f64) {
    engine
        .project
        .execute(ProjectAction::Mixer(mixer::MixerAction::SetVolume {
            id: mixer::StripId::Track(TrackId(1)),
            gain,
        }))
        .unwrap();
}

/// Old `a_change_moves_the_print_and_nothing_else_does`: the same values
/// print the same; a value changed, a list one longer, something there
/// against nothing, the same things in another order each print anew.
/// Here on the song's key, which what's rendered is kept by: the same song
/// listened to again is replayed; a fader changed is rendered; the fader
/// put back is the same song, replayed again; a track more, a send added
/// (something against nothing), the tracks in another order are each
/// rendered anew.
#[test]
fn a_change_moves_the_print_and_nothing_else_does() {
    let dir = tempfile::tempdir().unwrap();
    let engine = song(dir.path(), &["a", "b"]);
    assert_eq!(answered(&engine), Answered::Rendered);
    assert_eq!(answered(&engine), Answered::Replayed, "the same values, the same print");
    volume(&engine, 0.5);
    assert_eq!(answered(&engine), Answered::Rendered, "a value changed");
    volume(&engine, 1.0);
    assert_eq!(answered(&engine), Answered::Replayed, "put back: the same as before");
    engine
        .project
        .execute(
            track::TrackAction::AddTrack {
                track: Track::new(TrackId(3), "c"),
            }
            .into(),
        )
        .unwrap();
    assert_eq!(answered(&engine), Answered::Rendered, "length counts");
    engine
        .project
        .execute(ProjectAction::Routing(routing::RoutingAction::AddSend {
            send: Send {
                muted: true,
                ..Send::to_track(SendId(1), TrackId(1), TrackId(2))
            },
        }))
        .unwrap();
    assert_eq!(answered(&engine), Answered::Rendered, "something against nothing");
    engine
        .project
        .execute(
            track::TrackAction::MoveTrack {
                id: TrackId(2),
                to: 0,
                parent: None,
            }
            .into(),
        )
        .unwrap();
    assert_eq!(answered(&engine), Answered::Rendered, "the same in another order");
}
