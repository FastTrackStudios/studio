//! Old Studio's render core tests (24), ported: `6985ad98f`
//! `crates/studio-engine/daw/standalone/src/audio_engine/render/mod.rs`,
//! its five test modules: `live_input_tests` (5), `live_midi_tests` (2),
//! `poison_recovery_tests` (2) and `folder_routing_tests` (15). Folders,
//! mute and solo, the offline render of a point, live taps, the live
//! input and MIDI reaching their tracks, a panic on the control side not
//! stopping the render, and the render-ahead split.
//!
//! What changed in the port, said once:
//! - **The song.** Old `seeded()` seeded the media path (Vocals {Lead,
//!   BGV}, Drums {Kick, Snare}, Loop) and attached a constant 0.5 to every
//!   take. Here the same tracks are a song file opened by the engine, each
//!   leaf holding an audio item on a generated WAV in a temp folder: a sine
//!   of its own pitch and level, so a track mixed into the wrong place, or
//!   a span cut in the wrong place, shows (a constant can't show either).
//! - **The renderer.** Old tests rendered blocks from a `ProjectRenderer`
//!   at a frame of their choosing. Here a song plays through the offline
//!   engine from 0 (`render_wav`), after a stopped render that lets every
//!   fader reach what it was set to (the new faders ramp a change).
//! - **An offline render** (old `ProjectRenderer::offline` with `Offline {
//!   only, probes, fed }`) is the listening service's render of a point
//!   (`listen.render_points`): a copy of the song that renders only what
//!   feeds that point. There's no "only these tracks" set: what's left out
//!   of a point is everything that doesn't feed it. `Input` and `PreFx`
//!   are one point there (the mixdown's doc says so).
//! - **Live input** (old `mix_live_input_into_buses` over an `rtrb` ring)
//!   is `device-input` here: the device callback writes each block's input
//!   into a shared block just before the graph runs, and each monitored
//!   track's input node reads its channel from it. There's no ring, so
//!   there is no backlog to drop and nothing to count as an underrun; the
//!   two tests about the ring are ported as what they protected (the
//!   newest input is what's heard; a block short of input is silence after
//!   it).
//! - **Live MIDI** (old `drain_live_midi`, events tagged with a track's
//!   GUID) is `midi-ports`' `live` here: a message goes to every track
//!   whose route (input slot and channel) takes it. Routing by route
//!   replaces routing by GUID.
//! - **Poisoned locks.** The old tests poisoned two of the renderer's own
//!   mutexes from outside. The new engine's locks are its own; the same
//!   panics are made through its public surface: a plug-in host whose
//!   sound panics while the engine makes it, and a processor that panics
//!   inside a render.
//! - **Render-ahead** (old `Part`, `Feed`, the live set) isn't built:
//!   `features/engine/render-ahead` holds the setting and the tracks kept
//!   live, nothing renders ahead. Those tests are ignored with that
//!   reason, their songs built whole, ending at the call that isn't there.
//! - **A fed track** (old `Offline::fed`: a track's recorded output played
//!   in its place) isn't built: ignored.

use super::studio_parts;
use std::{
    collections::BTreeSet,
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use crate::{Config, Engine, Output};
use audio::{Audio, AudioBuffer};
use device_input::{Heard, Hearing, TrackInput, device_input};
use effect_chains::{EffectsAction, Owner};
use effect_making::{EffectStatus, Hosting, Unmade};
use item::{ItemAction, ItemId};
use jobs::Jobs as _;
use midi::{Midi, MidiEvent};
use midi_conventions::{Role as MidiRole, TRIGGER_LENGTH, click};
use midi_item::{MidiItem, Note, NoteId, TICKS_PER_QUARTER as Q};
use midi_ports::live::Route;
use mixer::{Input, MasterWord, MixerAction, Monitoring, StripId};
use plugin_host_fake::FakeHost;
use processor::{Format, Inputs, Media, Outputs, Port, Processor, Rig};
use project::{Project, ProjectAction};
use project_graph::{Makes, Plays, Role};
use render::{Listen, Listening, Point, ReadTaps, RenderPoints, Span, Tap};
use routing::{Channels, Destination, RoutingAction, Send, SendId};
use time::{Block, SampleRate, Samples};
use track::{Track, TrackAction, TrackId};
use transport::{Timeline, TimelineEvent, Transport, TransportAction};

const RATE: u32 = 48_000;
const BLOCK: u32 = 480;
/// Frames rendered while stopped before a song plays: every fader at what
/// it was set to.
const SETTLE: u64 = 4_800;

const VOCALS: TrackId = TrackId(1);
const LEAD: TrackId = TrackId(2);
const BGV: TrackId = TrackId(3);
const DRUMS: TrackId = TrackId(4);
const KICK: TrackId = TrackId(5);
const SNARE: TrackId = TrackId(6);
const LOOP: TrackId = TrackId(7);

/// A track of the seeded song: its id, name, folder, and (a leaf's) audio:
/// a sine's pitch and level.
type Seeded = (TrackId, &'static str, Option<TrackId>, Option<(f32, f32)>);

/// Old `seeded()`'s tracks, in order.
const TRACKS: [Seeded; 7] = [
    (VOCALS, "Vocals", None, None),
    (LEAD, "Lead", Some(VOCALS), Some((220.0, 0.1))),
    (BGV, "BGV", Some(VOCALS), Some((330.0, 0.08))),
    (DRUMS, "Drums", None, None),
    (KICK, "Kick", Some(DRUMS), Some((55.0, 0.3))),
    (SNARE, "Snare", Some(DRUMS), Some((440.0, 0.2))),
    (LOOP, "Loop", None, Some((110.0, 0.1))),
];

/// A song through an offline engine; its folder goes with it.
struct Song {
    engine: Engine,
    folder: tempfile::TempDir,
}

fn tone(hz: f32, amp: f32, seconds: f64) -> Vec<f32> {
    let n = (seconds * f64::from(RATE)) as usize;
    (0..n)
        .map(|i| (i as f32 * hz * std::f32::consts::TAU / RATE as f32).sin() * amp)
        .collect()
}

fn write_wav(path: &Path, samples: &[f32]) {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: RATE,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create(path, spec).unwrap();
    for sample in samples {
        writer.write_sample(*sample).unwrap();
    }
    writer.finalize().unwrap();
}

/// A WAV file's samples, interleaved.
fn samples(wav: Vec<u8>) -> Vec<f32> {
    hound::WavReader::new(std::io::Cursor::new(wav))
        .unwrap()
        .samples::<f32>()
        .map(Result::unwrap)
        .collect()
}

fn samples_at(path: &Path) -> Vec<f32> {
    hound::WavReader::open(path).unwrap().samples::<f32>().map(Result::unwrap).collect()
}

fn rms(s: &[f32]) -> f64 {
    if s.is_empty() {
        return 0.0;
    }
    (s.iter().map(|v| f64::from(*v).powi(2)).sum::<f64>() / s.len() as f64).sqrt()
}

/// The largest difference, sample for sample.
fn worst(a: &[f32], b: &[f32]) -> f32 {
    assert_eq!(a.len(), b.len(), "as long as each other");
    a.iter().zip(b).map(|(x, y)| (x - y).abs()).fold(0.0, f32::max)
}

/// Old `seeded()`: the song, `seconds` long, opened by an engine hosting
/// `hosting`'s plug-ins.
fn seeded_with(seconds: f64, hosting: Option<Hosting>) -> Song {
    let folder = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(folder.path().join("Media")).unwrap();
    let mut tracks = Vec::new();
    let mut items = Vec::new();
    for (id, name, parent, audio) in TRACKS {
        let mut entry = serde_json::json!({"id": id.0, "name": name});
        if let Some(parent) = parent {
            entry["parent"] = serde_json::json!(parent.0);
        }
        tracks.push(entry);
        if let Some((hz, amp)) = audio {
            write_wav(&folder.path().join(format!("Media/{name}.wav")), &tone(hz, amp, seconds));
            items.push(serde_json::json!({
                "id": id.0, "track": id.0, "kind": "audio", "position": 0.0, "length": seconds,
                "data": {"source": format!("Media/{name}.wav")}
            }));
        }
    }
    let song = folder.path().join("song.json");
    std::fs::write(&song, serde_json::json!({"tracks": tracks, "items": items}).to_string()).unwrap();
    let engine = studio_parts::start_hosting(
        Config {
            output: Output::Offline,
            block_frames: BLOCK,
            rate: SampleRate::constant(RATE),
            ..Config::default()
        },
        hosting,
    )
    .expect("the offline output always opens");
    engine.open(&song).expect("the song opens");
    engine.transport.execute(TransportAction::SetMetronome { on: false }).unwrap();
    Song { engine, folder }
}

fn seeded() -> Song {
    seeded_with(2.0, None)
}

fn mute(track: TrackId, muted: bool) -> ProjectAction {
    ProjectAction::Mixer(MixerAction::SetMute {
        id: StripId::Track(track),
        muted,
    })
}

fn solo(track: TrackId, soloed: bool) -> ProjectAction {
    ProjectAction::Mixer(MixerAction::SetSolo { id: track, soloed })
}

fn volume(strip: StripId, gain: f64) -> ProjectAction {
    ProjectAction::Mixer(MixerAction::SetVolume { id: strip, gain })
}

/// Block `id` running `effect` (`fts:delay`, `clap:…`).
fn effect_block(id: u64, effect: &str) -> signal::Block {
    let processor = plugin_host::PluginId::parse(effect).expect("format:id");
    let mut block = signal::Block::new(id.to_string(), signal::BlockKind::from_processor(&processor, String::new()));
    block.name = effect.into();
    block
}

/// `block` added at the end of `track`'s chain.
fn add_block(track: TrackId, block: signal::Block) -> ProjectAction {
    let action = signal::ChainAction::AddBlock {
        layer: signal::MAIN.into(),
        block,
        at: None,
    };
    ProjectAction::Effects(EffectsAction {
        owner: Owner::Track(track),
        action,
    })
}

impl Song {
    fn act(&self, actions: Vec<ProjectAction>) {
        self.engine.project.execute_all(actions).unwrap();
    }

    /// The first `frames` frames, played from 0, interleaved stereo.
    fn heard(&self, frames: u64) -> Vec<f32> {
        let transport = &self.engine.transport;
        let _ = transport.execute(TransportAction::Stop);
        self.engine.render_wav(SETTLE).unwrap();
        transport.execute(TransportAction::Seek { seconds: 0.0 }).unwrap();
        transport.execute(TransportAction::Play).unwrap();
        samples(self.engine.render_wav(frames).unwrap())
    }

    /// Each point rendered offline over `span` (frames from 0), interleaved stereo.
    fn points(&self, points: &[Point], from: u64, frames: u64) -> Vec<Vec<f32>> {
        let files = self
            .engine
            .listening
            .render_points(RenderPoints {
                points: points.to_vec(),
                span: Span::new(from as f64 / f64::from(RATE), (from + frames) as f64 / f64::from(RATE)),
                folder: Some(self.folder.path().join("Listen").display().to_string()),
                exact: true,
                master: None,
            })
            .expect("the points render");
        files.iter().map(|file| samples_at(Path::new(&file.path))).collect()
    }
}

fn point(track: TrackId, at: Tap) -> Point {
    Point { track, at }
}

// ── live input (old `live_input_tests`) ─────────────────────────────────

const INPUT_FORMAT: Format = Format {
    max_frames: 256,
    channels: 2,
    events: 8,
};

/// A device of `channels` channels whose channel `c` plays `(c + 1) / 10`
/// on every frame (`frames` of them).
fn device_block(channels: usize, frames: u32, value: impl Fn(usize, usize) -> f32) -> AudioBuffer {
    let mut device = AudioBuffer::new(channels as u16, frames);
    for channel in 0..channels {
        for (k, sample) in device.channel_mut(channel).iter_mut().enumerate() {
            *sample = value(channel, k);
        }
    }
    device
}

/// One block of `frames` through a track input hearing `channel` always,
/// from `reader`: its left side.
fn input_heard(reader: &device_input::InputReader, channel: u32, frames: u32) -> Vec<f32> {
    let (_, mut node) = TrackInput::new(
        reader.clone(),
        Hearing {
            channel,
            pair: false,
            heard: Heard::Always,
        },
    );
    let mut rig = Rig::new(&node, &INPUT_FORMAT);
    rig.clear_inputs(frames);
    rig.input::<Timeline>(0).unwrap().push(TimelineEvent {
        offset: 0,
        position: Samples(0),
        playing: true,
        bpm: 120.0,
        quarters_past: 0.0,
        metronome: false,
        rate: 1.0,
        fraction: 0.0,
        looping: Default::default(),
        meter: Default::default(),
    });
    rig.run(&mut node, &Block::new(0, frames, SampleRate::constant(RATE)));
    rig.output::<Audio>(0).unwrap().channel(0)[..frames as usize].to_vec()
}

/// Old `live_input_routes_channel_into_track_bus`: three tracks, the first
/// on input 3 (channel 2), the second on none, the third on input 1: each
/// hears its own channel on both sides; the one with no input has no input
/// node at all (old: its bus stayed silent and clean). The old `dirty`
/// flags have no counterpart.
#[test]
fn live_input_routes_channel_into_track_bus() {
    let frames = 8;
    let (mut writer, reader) = device_input(4, INPUT_FORMAT.max_frames as usize);
    writer.write(frames, &device_block(4, frames, |c, _| (c as f32 + 1.0) * 0.1));
    for (channel, value) in [(2, 0.3), (0, 0.1)] {
        let heard = input_heard(&reader, channel, frames);
        assert!(heard.iter().all(|s| (s - value).abs() < 1e-6), "channel {channel}: {heard:?}");
    }
    // The track with no input: not in the graph.
    let input = |id: u64, channel: Option<u32>| project::TrackEntry {
        strip: mixer::Strip {
            armed: true,
            monitoring: Monitoring::On,
            input: channel.map(|channel| Input::Audio { channel }),
            ..mixer::Strip::default()
        },
        ..project::TrackEntry::from(Track::new(TrackId(id), format!("t{id}")))
    };
    let project = project::ProjectState::from(project::Parts {
        tracks: vec![input(1, Some(2)), input(2, None), input(3, Some(0))],
        ..project::Parts::default()
    });
    let described = project_graph::describe(&project, &Makes::players(&[]));
    assert!(described.has_node(&Role::Input(TrackId(1))) && described.has_node(&Role::Input(TrackId(3))));
    assert!(!described.has_node(&Role::Input(TrackId(2))), "no input, no input node: silent");
}

/// Old `solo_skipped_track_gets_no_live_input`: a monitored track that
/// isn't part of what's soloed contributes nothing. Through the engine: the
/// offline device's inputs hear its own output 600 frames late; the click
/// on track 1, a monitored, armed mic on track 2 at half volume. With the
/// click soloed the mic isn't heard: the song is the click alone.
#[test]
fn solo_skipped_track_gets_no_live_input() {
    let played = |mic: bool, soloed: bool| {
        let engine = studio_parts::start(Config {
            output: Output::Offline,
            block_frames: 512,
            loopback: Some(audio_device::Latency {
                input_frames: 200,
                output_frames: 400,
            }),
            ..Config::default()
        })
        .unwrap();
        engine.transport.execute(TransportAction::SetMetronome { on: false }).unwrap();
        let mut content = MidiItem::new();
        for beat in 0..4 {
            content
                .notes
                .insert(NoteId(beat as u64), Note::new(beat * Q, TRIGGER_LENGTH, click::BEAT, 127));
        }
        let mut item = content.item(ItemId(1), TrackId(1), 0.0, 2.0);
        MidiRole::Click.write_into(&mut item.data);
        let mut actions: Vec<ProjectAction> = vec![
            TrackAction::AddTrack {
                track: Track::new(TrackId(1), "Click"),
            }
            .into(),
            ItemAction::AddItem { item }.into(),
        ];
        if mic {
            actions.extend([
                TrackAction::AddTrack {
                    track: Track::new(TrackId(2), "Mic"),
                }
                .into(),
                ProjectAction::Mixer(MixerAction::SetInput {
                    id: TrackId(2),
                    input: Some(Input::Audio { channel: 0 }),
                    port: None,
                }),
                ProjectAction::Mixer(MixerAction::SetRecordArm {
                    id: TrackId(2),
                    armed: true,
                }),
                ProjectAction::Mixer(MixerAction::SetMonitoring {
                    id: TrackId(2),
                    monitoring: Monitoring::On,
                }),
                volume(StripId::Track(TrackId(2)), 0.5),
            ]);
        }
        if soloed {
            actions.push(solo(TrackId(1), true));
        }
        engine.project.execute_all(actions).unwrap();
        engine.transport.execute(TransportAction::Play).unwrap();
        samples(engine.render_wav(48_000).unwrap())
    };
    let dry = played(false, false);
    assert!(dry.iter().any(|s| *s != 0.0), "the click plays");
    assert_ne!(played(true, false), dry, "not soloed: the mic is heard");
    assert_eq!(played(true, true), dry, "the click soloed: the mic gets nothing");
}

/// Old `backlog_past_one_spare_block_is_dropped`: five blocks queued (a
/// stall's worth) played the second-newest and kept one spare, not the
/// oldest, which would have kept the input four blocks late for ever. Here
/// the callback writes each block just before the graph runs, so there's
/// no queue: five blocks written, the one heard is the newest, never an
/// older one.
#[test]
fn backlog_past_one_spare_block_is_dropped() {
    let frames = 4;
    let (mut writer, reader) = device_input(2, INPUT_FORMAT.max_frames as usize);
    for block in 0..5 {
        writer.write(frames, &device_block(2, frames, |_, k| (block * frames as usize + k) as f32));
    }
    let heard = input_heard(&reader, 0, frames);
    let newest: Vec<f32> = (0..frames as usize).map(|k| (4 * frames as usize + k) as f32).collect();
    assert_eq!(heard, newest, "the newest block, not a stale one");
}

/// Old `short_ring_zero_fills_and_counts_underrun`: input for only half the
/// block: the first half is heard, the rest is silence. (The old ring
/// counted that as an underrun; with no ring here there's no counter: the
/// device hands its input with each block.)
#[test]
fn short_ring_zero_fills_and_counts_underrun() {
    let frames = 8;
    let (mut writer, reader) = device_input(2, INPUT_FORMAT.max_frames as usize);
    writer.write(frames / 2, &device_block(2, frames / 2, |c, _| (c as f32 + 1.0) * 0.1));
    let heard = input_heard(&reader, 1, frames);
    for (k, s) in heard.iter().enumerate() {
        let want = if k < frames as usize / 2 { 0.2 } else { 0.0 };
        assert!((s - want).abs() < 1e-6, "frame {k}: {s} against {want}");
    }
}

/// Old `out_of_range_channel_is_ignored`: a track on input 6 of a
/// two-channel device hears silence.
#[test]
fn out_of_range_channel_is_ignored() {
    let frames = 4;
    let (mut writer, reader) = device_input(2, INPUT_FORMAT.max_frames as usize);
    writer.write(frames, &device_block(2, frames, |c, _| (c as f32 + 1.0) * 0.1));
    assert!(input_heard(&reader, 5, frames).iter().all(|s| *s == 0.0));
}

// ── live MIDI (old `live_midi_tests`) ───────────────────────────────────

/// Old `drain_routes_events_to_the_matching_track_bucket`: three tracks'
/// MIDI inputs, each message handed to the ones whose route takes it, as
/// `midi_ports::live::MidiIn` hands it (its loop, over each tap's route):
/// track A takes channel 1 of input 0, track B channel 2 of input 0, track
/// C input 1. B gets the note, A the controller; a message no track's
/// route takes (old: an unknown GUID) is dropped, not merged.
#[test]
fn drain_routes_events_to_the_matching_track_bucket() {
    let routes = [
        Route {
            slot: Some(0),
            channel: Some(1),
        },
        Route {
            slot: Some(0),
            channel: Some(2),
        },
        Route {
            slot: Some(1),
            channel: None,
        },
    ];
    let control_change = MidiEvent {
        offset: 0,
        bytes: [0xb0, 7, 64],
        turn: None,
    };
    let arriving = [
        (0, MidiEvent::note_on(0, 1, 60, 100)),
        (0, control_change),
        (0, MidiEvent::note_off(0, 2, 60)),
    ];
    let mut buckets: Vec<Vec<MidiEvent>> = vec![Vec::new(); 3];
    for (slot, event) in arriving {
        for (route, bucket) in routes.iter().zip(&mut buckets) {
            if route.takes(slot, &event) {
                bucket.push(event);
            }
        }
    }
    assert_eq!(buckets[0], [control_change], "A: the controller");
    assert_eq!(buckets[1], [MidiEvent::note_on(0, 1, 60, 100)], "B: the note");
    assert!(buckets[2].is_empty(), "C: nothing; the message nobody takes is dropped");
}

/// Old `drained_events_merge_and_resort_with_collected_events`: a track's
/// played MIDI and its live input meet at its instrument merged in time
/// order (the graph merges every MIDI connection into an input with
/// `Midi::merge`); on one frame, the one merged first comes first.
#[test]
fn drained_events_merge_and_resort_with_collected_events() {
    let mut played = processor::Events::with_capacity(8);
    played.push(MidiEvent::note_on(0, 0, 48, 90));
    played.push(MidiEvent::note_off(256, 0, 48));
    let mut live = processor::Events::with_capacity(8);
    live.push(MidiEvent {
        offset: 128,
        bytes: [0xb0, 1, 100],
        turn: None,
    });
    live.push(MidiEvent::note_on(0, 0, 60, 100));
    Midi::merge(&mut played, &live, 512);
    let offsets: Vec<u32> = played.iter().map(|e| e.offset).collect();
    assert_eq!(offsets, [0, 0, 128, 256]);
    assert_eq!(
        played.as_slice()[0],
        MidiEvent::note_on(0, 0, 48, 90),
        "the played note first on its frame"
    );
    assert_eq!(played.as_slice()[1], MidiEvent::note_on(0, 0, 60, 100));
}

// ── a panic on the control side (old `poison_recovery_tests`) ───────────

/// A processor that panics the first time it runs.
struct PanicsOnce {
    inner: Box<dyn Processor>,
    armed: Arc<AtomicBool>,
}

impl Processor for PanicsOnce {
    fn name(&self) -> &'static str {
        self.inner.name()
    }

    fn ports(&self) -> &[Port] {
        self.inner.ports()
    }

    fn latency(&self) -> u32 {
        self.inner.latency()
    }

    fn process(&mut self, block: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        if self.armed.swap(false, Ordering::SeqCst) {
            panic!("a processor panics inside a render");
        }
        self.inner.process(block, inputs, outputs);
    }
}

/// The fake host, its sound made by `sound`.
fn hosting(
    host: &Arc<FakeHost>,
    sound: impl Fn(&FakeHost, plugin_host::InstanceId, f32) -> Result<Box<dyn Processor>, plugin_host::PluginError>
    + std::marker::Send
    + Sync
    + 'static,
) -> Hosting {
    let made = Arc::clone(host);
    Hosting {
        host: Arc::clone(host) as plugin_host::PluginHostRef,
        sound: Box::new(move |instance, rate, _| sound(&made, instance, rate)),
        reloading: None,
        feed: None,
        catalog: None,
        prepare_apart: None,
        late_answers: None,
        rescan: None,
        offline_failure: None,
    }
}

fn gain_block(id: u64) -> signal::Block {
    effect_block(id, &format!("clap:{}", plugin_host_fake::gain().id))
}

/// Old `render_survives_poisoned_plugin_instances`: a control-thread panic
/// while the plug-ins' map was held must not cascade: the control seams
/// answered and the next block rendered. Here the plug-in host's sound
/// panics while the engine makes a plug-in's node: the edit goes through,
/// the plug-in is reported unavailable (panicked) and its node passes its
/// sound through; the engine still reports its effects, makes the next
/// plug-in, and renders. (As first ported it asserted the panic came out of
/// the edit, `assert!(crashed.is_err(), "the making panicked")`, and that
/// the engine survived it: it didn't, the graph was left half-changed and
/// every later edit panicked. The panic is now caught where the node is
/// made, which keeps the old promise more strictly.)
#[test]
fn render_survives_poisoned_plugin_instances() {
    let host = Arc::new(FakeHost::new());
    let panics = Arc::new(AtomicBool::new(true));
    let armed = Arc::clone(&panics);
    let song = seeded_with(
        2.0,
        Some(hosting(&host, move |host, instance, rate| {
            if armed.swap(false, Ordering::SeqCst) {
                panic!("the plug-in host panics making a plug-in's sound");
            }
            host.processor(instance, rate)
        })),
    );
    let engine = &song.engine;
    let crashed = std::thread::scope(|scope| {
        scope
            .spawn(|| {
                engine.project.execute(add_block(KICK, gain_block(10))).unwrap();
                engine.latency().unwrap();
            })
            .join()
    });
    assert!(crashed.is_ok(), "the edit went through: the making's panic is caught");
    assert!(!panics.load(Ordering::SeqCst), "and it did panic");
    assert!(
        engine.effects().iter().any(|report| report.slot == Some(10)
            && matches!(
                &report.status,
                EffectStatus::Unavailable {
                    why: Unmade::Panicked { .. }
                }
            )),
        "the plug-in is reported, as panicked: {:?}",
        engine.effects()
    );
    // The control side answers, and makes the next one.
    let _ = engine.effects();
    engine.project.execute(add_block(SNARE, gain_block(11))).unwrap();
    engine.latency().unwrap();
    assert!(
        engine
            .effects()
            .iter()
            .any(|report| report.slot == Some(11) && matches!(report.status, EffectStatus::Ready { .. })),
        "{:?}",
        engine.effects()
    );
    // And the render keeps producing blocks.
    let out = samples(engine.render_wav(128).unwrap());
    assert_eq!(out.len(), 2 * 128);
}

/// Old `render_survives_poisoned_scratch`: the renderer's own scratch
/// mutex, poisoned, recovered and the next block rendered. Here a
/// processor panics inside a render (on a thread of its own, holding the
/// device the engine renders on); the next render gives its frames.
#[test]
fn render_survives_poisoned_scratch() {
    let host = Arc::new(FakeHost::new());
    let panics = Arc::new(AtomicBool::new(true));
    let armed = Arc::clone(&panics);
    let song = seeded_with(
        2.0,
        Some(hosting(&host, move |host, instance, rate| {
            Ok(Box::new(PanicsOnce {
                inner: host.processor(instance, rate)?,
                armed: Arc::clone(&armed),
            }) as Box<dyn Processor>)
        })),
    );
    let engine = &song.engine;
    engine.project.execute(add_block(KICK, gain_block(10))).unwrap();
    engine.transport.execute(TransportAction::Play).unwrap();
    let crashed = std::thread::scope(|scope| scope.spawn(|| engine.render_wav(256).map(drop)).join());
    assert!(crashed.is_err(), "the render panicked");
    assert!(!panics.load(Ordering::SeqCst));
    let out = samples(engine.render_wav(256).unwrap());
    assert_eq!(out.len(), 2 * 256);
}

// ── folders, mute, solo, offline renders (old `folder_routing_tests`) ───

/// Old `seed_populates_folder_parents` (a): opening the song files each
/// track in its folder; a folder is a track with tracks in it, and sits at
/// the top.
#[test]
fn seed_populates_folder_parents() {
    let song = seeded();
    let state = song.engine.project.state();
    let parent = |id: TrackId| state.tracks.get(id).expect("the track").parent;
    let is_folder = |id: TrackId| state.tracks.all().iter().any(|t| t.parent == Some(id));
    assert!(is_folder(VOCALS) && parent(VOCALS).is_none(), "Vocals folder");
    assert!(is_folder(DRUMS) && parent(DRUMS).is_none(), "Drums folder");
    assert!(!is_folder(LEAD));
    assert_eq!(parent(LEAD), Some(VOCALS));
    assert_eq!(parent(BGV), Some(VOCALS));
    assert_eq!(parent(KICK), Some(DRUMS));
    assert_eq!(parent(SNARE), Some(DRUMS));
    assert_eq!(parent(LOOP), None);
}

/// Old `snapshot_resolves_parent_idx` (b): the render snapshot resolved
/// each child's folder by index. No snapshot here: the graph the project
/// plays through (`project_graph::describe`) sends each child's fader into
/// its folder's fader, and a top-level track's into the master.
#[test]
fn snapshot_resolves_parent_idx() {
    const OUT: &[Port] = &[Port::output::<Audio>("out")];
    let song = seeded();
    let described = project_graph::describe(
        &song.engine.project.state(),
        &Makes::players(&[Plays {
            kind: "audio",
            outputs: OUT,
        }]),
    );
    let into = |from: TrackId| -> Vec<Role> {
        described
            .connections()
            .iter()
            .filter(|c| c.from == Role::Fader(from) && matches!(c.to, Role::Fader(_) | Role::Master))
            .map(|c| c.to)
            .collect()
    };
    assert_eq!(into(LEAD), [Role::Fader(VOCALS)]);
    assert_eq!(into(BGV), [Role::Fader(VOCALS)]);
    assert_eq!(into(KICK), [Role::Fader(DRUMS)]);
    assert_eq!(into(SNARE), [Role::Fader(DRUMS)]);
    assert_eq!(into(LOOP), [Role::Master]);
}

/// Old `muting_folder_silences_children` (c): muting a folder silences what
/// is in it, exactly as muting each of them does.
#[test]
fn muting_folder_silences_children() {
    let song = seeded();
    let base = song.heard(u64::from(BLOCK) * 4);
    assert!(rms(&base) > 0.01, "baseline should have audio");
    song.act(vec![mute(LEAD, true), mute(BGV, true)]);
    let leaves = song.heard(u64::from(BLOCK) * 4);
    song.act(vec![mute(LEAD, false), mute(BGV, false), mute(VOCALS, true)]);
    let folder = song.heard(u64::from(BLOCK) * 4);
    assert!(
        rms(&folder) < rms(&base) - 1e-4,
        "muting the Vocals folder must reduce master (base={:.4}, folder={:.4})",
        rms(&base),
        rms(&folder)
    );
    assert!(
        worst(&folder, &leaves) < 1e-4,
        "folder mute must cascade exactly like muting its children"
    );
}

/// Old `an_offline_render_of_only_some_tracks_probes_them_along_the_way`.
/// Old: one offline render of only Drums and Kick, read at points along
/// the kick and at the folder's input; the lead, not rendered, read
/// silent. Here each point is rendered offline alone, from only what
/// feeds it: the kick's media; its post-FX (old pre-fader: no effects,
/// its input); after its fader at 0.5; the Drums folder's input, the kick
/// and the snare (the snare is in the folder: no "only" set leaves it out
/// here) and nothing else — the vocals and the loop, which don't feed it,
/// are left out and silent; the lead's input, the lead alone.
#[test]
fn an_offline_render_of_only_some_tracks_probes_them_along_the_way() {
    let song = seeded();
    song.act(vec![volume(StripId::Track(KICK), 0.5)]);
    let read = song.points(
        &[
            point(KICK, Tap::Input),
            point(KICK, Tap::PostFx),
            point(KICK, Tap::PostFader),
            point(DRUMS, Tap::PreFx),
            point(LEAD, Tap::PreFx),
            point(SNARE, Tap::PostFader),
        ],
        0,
        u64::from(BLOCK),
    );
    let (input, pre, post, folder, lead, snare) = (&read[0], &read[1], &read[2], &read[3], &read[4], &read[5]);
    assert!(rms(input) > 0.01, "the kick's media: {}", rms(input));
    assert!(worst(pre, input) < 1e-6, "no FX: pre-fader is its input");
    let (l, _) = mixer::balance(0.0);
    let through: Vec<f32> = input.iter().map(|s| s * 0.5 * l as f32).collect();
    assert!(worst(post, &through) < 1e-4, "post-fader is its input through the fader");
    let drums: Vec<f32> = post.iter().zip(snare).map(|(k, s)| k + s).collect();
    assert!(
        worst(folder, &drums) < 1e-4,
        "the folder's input is the kick and the snare, nothing else"
    );
    let own: Vec<f32> = tone(220.0, 0.1, f64::from(BLOCK) / f64::from(RATE))
        .iter()
        .flat_map(|s| [*s, *s])
        .collect();
    assert!(worst(lead, &own) < 1e-4, "the lead's input is the lead alone");
}

/// Old `a_recorded_probe_is_its_blocks_joined`: a point recorded over a
/// span (frames 300 to 2,300) is the same signal, sample for sample, as the
/// same point rendered from the start over six 512-frame blocks, cut where
/// the span is. Here both are offline renders of the point
/// (`listen.render_points`), one over the blocks, one over the span.
#[test]
fn a_recorded_probe_is_its_blocks_joined() {
    let song = seeded();
    let points = [point(KICK, Tap::Input), point(KICK, Tap::PostFader), point(DRUMS, Tap::PreFx)];
    let joined = song.points(&points, 0, 6 * 512);
    let recorded = song.points(&points, 300, 2_000);
    assert_eq!(recorded.len(), points.len());
    for (j, r) in joined.iter().zip(&recorded) {
        assert!(j.iter().any(|s| s.abs() > 0.0));
        assert_eq!(&j[600..4_600], &r[..], "a recording is its blocks");
    }
}

/// Old `an_offline_render_keeps_the_song_it_began_with`: an offline render
/// is of the song as it was when it began: an edit made while it renders
/// (a fader, a mute) isn't heard in it, sample for sample the same as a
/// render nobody touched; the edit stands for what plays and the next
/// render. Here the render is the whole song's (`listen.render_mix`, a
/// job with its progress), on a thread of its own; the edit is made once
/// its job has rendered some of it and not all.
#[test]
fn an_offline_render_keeps_the_song_it_began_with() {
    let song = seeded_with(20.0, None);
    let engine = &song.engine;
    let render = |name: &str| {
        let files = engine
            .listening
            .render_mix(render::RenderMix {
                request: render::RenderRequest {
                    naming: render::Naming {
                        folder: name.into(),
                        pattern: "$project".into(),
                    },
                    ..render::RenderRequest::default()
                },
                change: Vec::new(),
                bypass_signal: false,
                exact: true,
                full: false,
            })
            .expect("a render");
        samples_at(&song.folder.path().join(&files[0].path))
    };
    let untouched = render("Untouched");
    assert!(rms(&untouched) > 0.01);
    let (edited_during, edited) = std::thread::scope(|scope| {
        let rendering = scope.spawn(|| render("Edited"));
        let mut edited = false;
        while !rendering.is_finished() {
            if engine.jobs.list().iter().any(|job| job.done > 0 && job.done < job.total) {
                song.act(vec![volume(StripId::Track(KICK), 0.1), mute(LEAD, true)]);
                edited = true;
                break;
            }
            std::thread::yield_now();
        }
        (rendering.join().unwrap(), edited)
    });
    assert!(edited, "the render finished before the edit could be made while it ran");
    assert_eq!(edited_during.len(), untouched.len());
    assert!(
        edited_during == untouched,
        "the edit was heard mid-render: worst {}",
        worst(&edited_during, &untouched)
    );
    // The edit stands: what plays, and the next render, hear it.
    let frames = 4 * u64::from(BLOCK);
    let live = song.heard(frames);
    let next = render("Next");
    // Past play's fade-in (`transport::DECLICK_FRAMES`, stereo), which a
    // render doesn't have.
    let faded = 2 * transport::DECLICK_FRAMES as usize;
    assert!(
        worst(&live[faded..], &next[faded..live.len()]) < 1e-6,
        "what plays is the next render"
    );
    assert_ne!(next[..live.len()], untouched[..live.len()]);
}

/// Old `a_live_tap_hands_over_what_plays_through_its_point`: while the song
/// plays, a point of a track is copied out block by block, the same as an
/// offline render of that point; a tap too small for what's played drops
/// blocks and says how many; closed, nothing more arrives. Here a tap is
/// read as figures (what `listen.read_live_taps` gives), so "the same" is
/// the same figures as a listen of the point over the same half second;
/// a tap keeps at least a second (old: a 600-frame ring), so three seconds
/// unread over one kept drop the blocks of two.
#[test]
fn a_live_tap_hands_over_what_plays_through_its_point() {
    let song = seeded();
    let at = Point::post_fader(KICK);
    let engine = &song.engine;
    engine.listening.open_live_tap(at.clone(), Some(2.0)).unwrap();
    let _ = song.heard(u64::from(RATE));
    let read = engine.listening.read_live_taps(ReadTaps {
        point: Some(at.clone()),
        seconds: Some(0.5),
    });
    let tapped = read[0].figures.clone().expect("it heard the kick");
    assert_eq!(read[0].state.dropped_blocks, 0);
    let listened = engine
        .listening
        .listen(Listen {
            points: vec![at.clone()],
            span: Span::new(0.5, 1.0),
            solo: BTreeSet::new(),
            fresh: true,
            exact: true,
            bands: render::Bands::default(),
        })
        .unwrap();
    let want = &listened.points[0].figures;
    assert!(tapped.rms_dbfs > -40.0, "{tapped:?}");
    for (what, a, b) in [
        ("rms", tapped.rms_dbfs, want.rms_dbfs),
        ("peak", tapped.loudness.peak_dbfs, want.loudness.peak_dbfs),
        ("crest", tapped.crest_db, want.crest_db),
        ("correlation", tapped.correlation, want.correlation),
    ] {
        assert!((a - b).abs() < 1e-6, "{what}: tapped {a}, listened {b}");
    }
    // A small tap, unread for three seconds, drops the blocks of two.
    let small = seeded_with(4.0, None);
    small.engine.listening.open_live_tap(at.clone(), Some(1.0)).unwrap();
    let _ = small.heard(3 * u64::from(RATE));
    let read = small.engine.listening.read_live_taps(ReadTaps {
        point: Some(at.clone()),
        seconds: Some(5.0),
    });
    assert_eq!(
        read[0].state.dropped_blocks,
        2 * u64::from(RATE / BLOCK) + SETTLE / u64::from(BLOCK)
    );
    // Closed, nothing more arrives.
    assert!(engine.listening.close_live_tap(at.clone()));
    let _ = engine.render_wav(u64::from(BLOCK)).unwrap();
    assert!(
        engine
            .listening
            .read_live_taps(ReadTaps {
                point: None,
                seconds: None
            })
            .is_empty()
    );
}

/// Old `a_fed_track_sounds_as_it_did_when_it_was_rendered`: the kick's
/// output recorded by one offline render (its post-fader point) and fed
/// into the next in its place (old `Offline::fed`, `Fed { start, samples,
/// latency }`): the Drums folder's input, rendered again with the kick fed,
/// is sample for sample what it was, and so is the kick's own point.
#[test]
#[ignore = "not built: feeding a track's rendered output into an offline render in its place (old Offline::fed); a render of a point plays every track that feeds it from its items"]
fn a_fed_track_sounds_as_it_did_when_it_was_rendered() {
    let song = seeded();
    let first = song.points(&[Point::post_fader(KICK), point(DRUMS, Tap::PreFx)], 0, 4 * 512);
    assert!(rms(&first[1]) > 0.01);
    unimplemented!(
        "an offline render that plays `first[0]` in the kick's place, then: the folder hears the kick as it was (first[1] again), and the kick's point is first[0]"
    );
}

/// Old `soloing_leaf_isolates_it` (d): soloing a track sounds exactly as
/// muting every other track does.
#[test]
fn soloing_leaf_isolates_it() {
    let song = seeded();
    let others = [LEAD, BGV, SNARE, LOOP];
    song.act(others.iter().map(|t| mute(*t, true)).collect());
    let only_kick = song.heard(u64::from(BLOCK) * 4);
    song.act(others.iter().map(|t| mute(*t, false)).collect());
    song.act(vec![solo(KICK, true)]);
    let soloed = song.heard(u64::from(BLOCK) * 4);
    assert!(rms(&soloed) > 0.01, "soloed kick should be audible");
    assert!(
        worst(&soloed, &only_kick) < 1e-4,
        "solo must isolate exactly like muting all other tracks"
    );
}

/// Old `soloing_folder_keeps_children_audible` (d′): soloing a folder plays
/// its whole sub-mix (what's in it isn't soloed itself, and must not be
/// silenced for it), and nothing else.
#[test]
fn soloing_folder_keeps_children_audible() {
    let song = seeded();
    let others = [KICK, SNARE, LOOP];
    song.act(others.iter().map(|t| mute(*t, true)).collect());
    let only_vocals = song.heard(u64::from(BLOCK) * 4);
    song.act(others.iter().map(|t| mute(*t, false)).collect());
    assert!(rms(&only_vocals) > 0.01, "reference vocal sub-mix must be audible");
    song.act(vec![solo(VOCALS, true)]);
    let solo_folder = song.heard(u64::from(BLOCK) * 4);
    assert!(
        rms(&solo_folder) > 0.01,
        "soloing the Vocals folder silenced its children (rms={:.5})",
        rms(&solo_folder)
    );
    assert!(
        worst(&solo_folder, &only_vocals) < 1e-4,
        "folder solo must isolate to exactly the folder's children"
    );
}

// ── render-ahead (old `Part`, `Feed`, the live set) ─────────────────────

/// Old `split_song`: the seeded song made to need both halves: Lead armed
/// and monitoring (live, and so its Vocals folder); Loop sending into
/// Vocals and Kick keying Lead's sidechain (tracks ahead feeding live
/// ones); an effect with memory on Lead, Kick and Drums (old: the `Smear`
/// test plug-in, a one-pole lowpass plus half its key; here a gate keyed
/// on Lead, a delay on Kick and Drums); BGV muted, the master at 0.8;
/// `solo` soloed too.
fn split_song(solo_too: Option<TrackId>) -> Song {
    let song = seeded();
    let mut actions = vec![
        ProjectAction::Mixer(MixerAction::SetInput {
            id: LEAD,
            input: Some(Input::Audio { channel: 0 }),
            port: None,
        }),
        ProjectAction::Mixer(MixerAction::SetMonitoring {
            id: LEAD,
            monitoring: Monitoring::On,
        }),
        ProjectAction::Mixer(MixerAction::SetRecordArm { id: LEAD, armed: true }),
        add_block(LEAD, effect_block(10, "fts:gate")),
        add_block(KICK, effect_block(11, "fts:delay")),
        add_block(DRUMS, effect_block(12, "fts:delay")),
        ProjectAction::Routing(RoutingAction::AddSend {
            send: Send::to_track(SendId(1), LOOP, VOCALS),
        }),
        ProjectAction::Routing(RoutingAction::AddSend {
            send: Send::new(
                SendId(2),
                KICK,
                Destination::Track {
                    track: LEAD,
                    channels: Channels { start: 2, count: 2 },
                },
            ),
        }),
        mute(BGV, true),
        volume(StripId::Master(MasterWord::Master), 0.8),
    ];
    if let Some(track) = solo_too {
        actions.push(solo(track, true));
    }
    song.act(actions);
    song
}

/// Old `a_monitored_track_and_what_it_feeds_are_live`: Lead (armed and
/// monitoring) and Vocals (which it feeds) are live; BGV, Kick, Snare,
/// Drums and Loop render ahead.
#[test]
#[ignore = "not built: render-ahead (features/engine/render-ahead holds the setting and the tracks kept live; nothing works out a live set or renders ahead)"]
fn a_monitored_track_and_what_it_feeds_are_live() {
    let song = split_song(None);
    assert_eq!(song.engine.effects().len(), 3, "the effects are in");
    unimplemented!("which tracks render live: Lead and Vocals; BGV, Kick, Snare, Drums and Loop ahead");
}

/// Old `a_track_is_live_when_it_is_worked_on`: a track set to render live
/// (REAPER's "no anticipative FX", here `live_tracks.set_track_render_live`),
/// one with a plug-in's window open, and one just played over live MIDI are
/// live, with what they feed (Kick, and Drums), and go back to rendering
/// ahead after.
#[test]
#[ignore = "not built: render-ahead (the tracks kept live are document state, live_tracks.set_track_render_live; nothing works out a live set from them, an open editor or live MIDI)"]
fn a_track_is_live_when_it_is_worked_on() {
    let song = split_song(None);
    let set = |live: bool| {
        let body = serde_json::json!({"action": "live_tracks.set_track_render_live", "track": KICK.0, "live": live});
        let action = actions::Action::from_value(serde_json::from_value(body).unwrap()).expect("the action");
        song.engine
            .run(actions::Request {
                by: session::Author::LOCAL,
                action,
            })
            .unwrap();
    };
    set(true);
    unimplemented!(
        "which tracks render live: Kick and Drums now; after set(false), neither; with Kick's plug-in window open, Kick; played over live MIDI, Kick"
    );
}

/// Old `ahead_and_live_together_are_the_whole_song`: six blocks of 256 of
/// the split song rendered whole, and rendered as an ahead part handing a
/// live part its feed (fresh plug-ins each), are the same within 1e-6:
/// folders, sends into a live bus, a key into a live sidechain, effects
/// with memory, a mute and the master's fader. And the live part alone,
/// fed nothing, differs from the whole by more than 1e-3: the tracks ahead
/// are heard only through the feed.
#[test]
#[ignore = "not built: render-ahead (no ahead part, no live part, no feed between them)"]
fn ahead_and_live_together_are_the_whole_song() {
    let whole = split_song(None).heard(6 * 256);
    assert!(rms(&whole) > 0.01, "the song is heard");
    unimplemented!(
        "the same song rendered as an ahead part and a live part fed by it, block by block: the whole song; the live part alone isn't"
    );
}

/// Old `ahead_and_live_together_are_the_whole_song_under_a_solo`: the same
/// with Vocals, Kick or Lead soloed (four blocks of 192), which routes some
/// tracks only into what they feed.
#[test]
#[ignore = "not built: render-ahead (no ahead part, no live part, no feed between them)"]
fn ahead_and_live_together_are_the_whole_song_under_a_solo() {
    for soloed in [VOCALS, KICK, LEAD] {
        let whole = split_song(Some(soloed)).heard(4 * 192);
        assert!(rms(&whole) > 0.01, "the song is heard");
    }
    unimplemented!("each solo rendered as an ahead part and a live part fed by it: the whole song");
}

/// Old `a_feed_for_another_live_set_is_left_alone`: a feed made for another
/// live set (its print not this one's; 128 frames, its master all 1.0) is
/// not taken: the live part plays without the tracks ahead (every sample
/// under 0.99) rather than on the wrong buses.
#[test]
#[ignore = "not built: render-ahead (no feed, no live set's print)"]
fn a_feed_for_another_live_set_is_left_alone() {
    let _song = split_song(None);
    unimplemented!("a live part handed a feed of another live set: it plays without it");
}
