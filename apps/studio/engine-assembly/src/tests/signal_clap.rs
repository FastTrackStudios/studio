//! Signal as a CLAP on a track, the way Session plays it: Studio's engine
//! (the one Session runs), Signal's bundle (`apps/signal/clap`) sandboxed
//! as every CLAP is, `timeline-notes.draft/1` between them
//! (`docs/specs/clap-timeline-notes.md`), the proof legato patch
//! (`test_plugins::legato`) whose transitions spike where they arrive.
//!
//! - The track's MIDI is played from the timeline: every transition
//!   starts before its note and arrives on the note's grid frame, with no
//!   track delay and no reported latency.
//! - A render from the middle (inside a transition, mid-sustain, in a
//!   release tail) is the render from the top over their overlap, sample
//!   for sample: the transition resumes at its right point.
//! - A loop wrap is a start like any other: after it, the loop's render.
//! - The same phrase played on the virtual keyboard into an armed track
//!   plays the patch's live version: each transition starts at the key and
//!   arrives its live length (40 ms) later; nothing is delayed.

use super::studio_parts;
use std::sync::Arc;

use crate::{Config, Engine, Output};
use item::{ItemAction, ItemId};
use midi_item::{Body, CurveShape, Event, EventId, Message, MidiItem, Note, NoteId, TICKS_PER_QUARTER as Q};
use midi_ports::{Clock, fake::Computer};
use mixer::{Input, MixerAction, Monitoring};
use project::{Project, ProjectAction};
use test_plugins::legato::{self, LIVE_TRANSITION_MS, RATE};
use track::{Track, TrackAction, TrackId};
use transport::{Transport, TransportAction};

const BLOCK: u32 = 512;
/// 120 bpm: a quarter note is half a second.
const QN: usize = RATE as usize / 2;

/// The phrase: one legato line, slow then fast then fast, CC1 at 100.
/// (pitch, start QN, length QN, velocity).
const PHRASE: [(u8, f64, f64, u8); 4] = [(60, 0.0, 2.05, 90), (62, 2.0, 2.05, 30), (64, 4.0, 2.05, 110), (65, 6.0, 2.0, 100)];

/// The legato notes' grid frames.
fn grid() -> Vec<usize> {
    PHRASE
        .iter()
        .skip(1)
        .map(|(_, start, _, _)| (start * QN as f64).round() as usize)
        .collect()
}

fn ms(frames: i64) -> f64 {
    frames as f64 * 1000.0 / f64::from(RATE)
}

/// The proof patch, in a folder for the life of the test.
struct Patch {
    _folder: tempfile::TempDir,
    spec: std::path::PathBuf,
}

fn patch() -> Patch {
    let folder = tempfile::tempdir().expect("a temp folder");
    let written = legato::write(folder.path()).expect("the proof patch writes");
    Patch {
        _folder: folder,
        spec: written.spec,
    }
}

/// An offline engine with Signal's folder hosted (the scan's helper and
/// the sandbox's child built beside the tests).
fn engine() -> Engine {
    engine_with_blocks(BLOCK)
}

/// [`engine`] rendering in blocks of `block_frames`.
fn engine_with_blocks(block_frames: u32) -> Engine {
    test_plugins::binary("clap-host", "clap-scan");
    test_plugins::binary("sandboxed-plugin", "sandboxed-plugin");
    let config = Config {
        output: Output::Offline,
        block_frames,
        ..Config::default()
    };
    let engine = studio_parts::start(Config {
        transport: super::already_playing(&config),
        ..config
    })
    .expect("the offline output always opens");
    crate::tests::host_and_find(&engine, vec![test_plugins::signal().to_path_buf()]);
    engine.transport.execute(TransportAction::SetMetronome { on: false }).unwrap();
    engine
}

/// Signal on track `track`, playing `patch` (named in its saved state, as
/// a project keeps it).
fn signal_on(engine: &Engine, track: u64, patch: &Patch) {
    signal_on_live(engine, track, patch, None);
}

/// [`signal_on`] with the instance's saved live setting, in Signal's words.
fn signal_on_live(engine: &Engine, track: u64, patch: &Patch, live: Option<&str>) {
    use base64::Engine as _;
    let processor = plugin_host::PluginId::parse(&format!("clap:{}", test_plugins::SIGNAL)).expect("format:id");
    let mut block = signal::Block::new(
        (track * 10).to_string(),
        signal::BlockKind::from_processor(&processor, String::new()),
    );
    block.state = Some(base64::engine::general_purpose::STANDARD.encode(test_plugins::signal_state_live(&patch.spec, live)));
    let action = signal::ChainAction::AddBlock {
        layer: signal::MAIN.into(),
        block,
        at: None,
    };
    engine
        .project
        .execute(ProjectAction::Effects(effect_chains::EffectsAction {
            owner: effect_chains::Owner::Track(TrackId(track)),
            action,
        }))
        .unwrap();
}

/// Track 1 holding the phrase as one MIDI item from 0.
fn phrase_track(engine: &Engine) {
    phrase_track_with(engine, &[]);
}

/// [`phrase_track`], with program changes `(qn, program)` in the item.
fn phrase_track_with(engine: &Engine, programs: &[(f64, u8)]) {
    phrase_track_shaped(engine, programs, Some(100));
}

/// The phrase's track with program changes, and CC1 at `cc1` from the
/// start (`None`: no controller, the sampler's default).
fn phrase_track_shaped(engine: &Engine, programs: &[(f64, u8)], cc1: Option<u8>) {
    let mut content = MidiItem::new();
    let tick = |qn: f64| (qn * Q as f64).round() as i64;
    for (i, (pitch, start, length, velocity)) in PHRASE.iter().enumerate() {
        content
            .notes
            .insert(NoteId(i as u64), Note::new(tick(*start), tick(*length), *pitch, *velocity));
    }
    if let Some(value) = cc1 {
        content.events.insert(
            EventId(1),
            Event {
                at: 0,
                body: Body::Channel {
                    channel: 0,
                    message: Message::Controller { controller: 1, value },
                    shape: CurveShape::default(),
                },
            },
        );
    }
    for (n, (qn, program)) in programs.iter().enumerate() {
        content.events.insert(
            EventId(10 + n as u64),
            Event {
                at: tick(*qn),
                body: Body::Channel {
                    channel: 0,
                    message: Message::Program { program: *program },
                    shape: CurveShape::default(),
                },
            },
        );
    }
    let item = content.item(ItemId(1), TrackId(1), 0.0, 4.5);
    engine
        .project
        .execute_all(vec![
            TrackAction::AddTrack {
                track: Track::new(TrackId(1), "Strings"),
            }
            .into(),
            ItemAction::AddItem { item }.into(),
        ])
        .unwrap();
}

/// `frames` rendered from `from`, played from there (stopped, sought,
/// played: one block, nothing faded in).
fn render_from(engine: &Engine, from: usize, frames: usize) -> Vec<f32> {
    let _ = engine.transport.execute(TransportAction::Stop);
    engine
        .transport
        .execute(TransportAction::Seek {
            seconds: from as f64 / f64::from(RATE),
        })
        .unwrap();
    engine.transport.execute(TransportAction::Play).unwrap();
    let wav = engine.render_wav(frames as u64).unwrap();
    let mut reader = hound::WavReader::new(std::io::Cursor::new(wav)).expect("a WAV file");
    reader.samples::<f32>().map(|sample| sample.expect("a sample")).collect()
}

/// The engine with the phrase on Signal, ready: its patch loaded, its
/// timeline read and annotated (on threads of the plug-in's own, so
/// rendered until the three transitions are heard, at most a few times).
fn ready(patch: &Patch) -> Engine {
    ready_with_blocks(patch, BLOCK)
}

/// [`ready`] on an engine rendering in blocks of `block_frames`.
fn ready_with_blocks(patch: &Patch, block_frames: u32) -> Engine {
    let engine = engine_with_blocks(block_frames);
    phrase_track(&engine);
    signal_on(&engine, 1, patch);
    // Its claim is read on the report timer.
    engine.report();
    for _ in 0..50 {
        if legato::arrivals(&render_from(&engine, 0, 9 * QN)).len() == 3 {
            return engine;
        }
    }
    panic!("Signal never played the phrase from its timeline");
}

/// An offline render through Signal's CLAP, as Session bounces it, is the
/// same bytes every time: two fresh engines (each warmed until the patch
/// answers, however many renders that took) write the same WAV file, and so
/// does a second render on the same engine. An engine running other block
/// sizes (a host such as REAPER picks its own) renders the same samples:
/// what an instrument null test between two hosts needs from Signal.
#[test]
fn an_offline_render_through_signal_is_the_same_bytes_every_time_and_at_any_block_size() {
    let patch = patch();
    let frames = 9 * QN;
    let first = ready(&patch);
    let reference = render_wav(&first, frames);
    assert_eq!(legato::arrivals(&samples(&reference)).len(), 3, "it plays the phrase");
    assert!(render_wav(&first, frames) == reference, "a second render on the same engine");
    drop(first);
    let again = ready(&patch);
    assert!(render_wav(&again, frames) == reference, "a fresh engine writes the same file");
    drop(again);
    let heard = samples(&reference);
    for block in [64, 128, 1024] {
        let other = samples(&render_wav(&ready_with_blocks(&patch, block), frames));
        let differ: Vec<usize> = heard
            .iter()
            .zip(&other)
            .enumerate()
            .filter(|(_, (a, b))| a.to_bits() != b.to_bits())
            .map(|(i, _)| i / 2)
            .collect();
        assert_eq!(other.len(), heard.len(), "blocks of {block}: the same length");
        assert!(
            differ.is_empty(),
            "blocks of {block}: {} samples differ from {BLOCK}'s, the first at frame {:?}",
            differ.len(),
            differ.first()
        );
    }
}

/// The WAV file of `frames` played from the top (stopped, sought, played).
fn render_wav(engine: &Engine, frames: usize) -> Vec<u8> {
    let _ = engine.transport.execute(TransportAction::Stop);
    engine.transport.execute(TransportAction::Seek { seconds: 0.0 }).unwrap();
    engine.transport.execute(TransportAction::Play).unwrap();
    engine.render_wav(frames as u64).unwrap()
}

/// A WAV file's samples.
fn samples(wav: &[u8]) -> Vec<f32> {
    let mut reader = hound::WavReader::new(std::io::Cursor::new(wav)).expect("a WAV file");
    reader.samples::<f32>().map(|sample| sample.expect("a sample")).collect()
}

#[test]
fn signal_plays_its_tracks_timeline_and_lands_every_transition_on_the_grid() {
    let patch = patch();
    let engine = ready(&patch);
    let audio = render_from(&engine, 0, 9 * QN);
    let (starts, arrivals) = (legato::transition_starts(&audio), legato::arrivals(&audio));
    for ((grid, start), arrival) in grid().iter().zip(&starts).zip(&arrivals) {
        println!(
            "Session, playback: note at {:>6.1} ms, transition starts {:>+7.1} ms, arrives {:>+5.1} ms",
            ms(*grid as i64),
            ms(*start as i64 - *grid as i64),
            ms(*arrival as i64 - *grid as i64)
        );
        assert!(arrival.abs_diff(*grid) <= 1, "arrival {arrival} for the note at {grid}");
        assert!(start < grid, "started early: {start} for {grid}");
    }
    assert_eq!(arrivals.len(), 3, "{arrivals:?}");
    let reports = engine.effects();
    let report = reports.iter().find(|r| r.effect.contains("signal")).expect("Signal's slot");
    assert!(report.plays_from_timeline, "it claimed its timeline: {report:?}");
    println!("Session, playback: Signal's reported latency {:?}", report.status);
}

#[test]
fn a_render_from_the_middle_is_the_render_from_the_top_sample_for_sample() {
    let patch = patch();
    let engine = ready(&patch);
    let length = 9 * QN;
    let top = render_from(&engine, 0, length);
    let slow = grid()[0];
    for (from, what) in [
        (slow - 6_000, "inside the slow legato transition"),
        (slow + 4_800, "mid-sustain"),
        (grid()[1] - 2_400, "inside a fast transition"),
        (8 * QN + 2_000, "in the last note's release"),
    ] {
        let middle = render_from(&engine, from, length - from);
        let overlap = &top[from * 2..];
        let worst = overlap.iter().zip(&middle).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
        println!(
            "Session, null from {:>6.1} ms ({what}): largest difference {worst:e}",
            ms(from as i64)
        );
        assert_eq!(worst, 0.0, "from {from} ({what})");
        assert!(
            middle[..200].iter().any(|s| *s != 0.0) || overlap[..200].iter().all(|s| *s == 0.0),
            "{what}: sounding from its first frame"
        );
    }
}

#[test]
fn a_loop_wrap_plays_the_loop_as_a_start_there_would() {
    let patch = patch();
    let engine = ready(&patch);
    // Loop QN 3 to 5: through the fast transition into QN 4.
    let (start, end) = (3 * QN, 5 * QN);
    let seconds = |frames: usize| frames as f64 / f64::from(RATE);
    engine
        .transport
        .execute(TransportAction::SetLoopRange {
            start: seconds(start),
            end: seconds(end),
        })
        .unwrap();
    engine.transport.execute(TransportAction::SetLooping { on: true }).unwrap();
    let length = end - start;
    let looped = render_from(&engine, start, 3 * length);
    let once = &looped[..length * 2];
    for pass in 1..3 {
        let again = &looped[pass * length * 2..(pass + 1) * length * 2];
        let worst = once.iter().zip(again).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
        println!("Session, loop pass {pass}: largest difference from the first {worst:e}");
        assert_eq!(worst, 0.0, "pass {pass} is the first pass");
    }
    assert_eq!(legato::arrivals(once).len(), 1, "the fast transition lands in the loop");
}

/// A loop set through the engine reaches every timeline at once (the loop
/// the mix gives with them), not on the next report: a plug-in that plans
/// from its timeline knows where it wraps before it gets there. Cleared,
/// the same.
#[test]
fn a_loop_set_through_the_engine_reaches_the_timelines_at_once() {
    let patch = patch();
    let engine = ready(&patch);
    let seconds = |frames: usize| frames as f64 / f64::from(RATE);
    let given = || engine.mix.lock().unwrap().looping;
    engine
        .move_transport(TransportAction::SetLoopRange {
            start: seconds(4 * QN),
            end: seconds(6 * QN),
        })
        .unwrap();
    engine.move_transport(TransportAction::SetLooping { on: true }).unwrap();
    assert_eq!(given(), Some((2.0, 3.0)), "with no report between");
    engine.move_transport(TransportAction::SetLooping { on: false }).unwrap();
    assert_eq!(given(), None);
}

/// A note into the virtual keyboard, as `session do` sends it.
fn key(engine: &Engine, note: u8, velocity: u8, on: bool) {
    let body: action_call::Value = serde_json::from_value(serde_json::json!({
        "action": "midi_device.virtual_note", "note": note, "velocity": velocity, "channel": 1, "on": on,
    }))
    .unwrap();
    engine
        .run(actions::Request {
            by: session::Author::LOCAL,
            action: actions::Action::from_value(body).unwrap(),
        })
        .expect("played");
}

/// The phrase played on the virtual keyboard into Signal (saved with
/// `live`), stopped: each key after the first, with where its transition
/// starts and arrives (frames from the phrase's start).
fn played_on_the_keyboard(live: Option<&str>) -> Vec<(usize, usize, usize)> {
    let patch = patch();
    let engine = engine();
    let _ = engine.transport.execute(TransportAction::Stop);
    let clock = Clock::manual(0);
    let ports = Arc::new(Computer::new().ports("signal clap tests", clock.clone()).unwrap());
    engine.open_midi(ports);
    engine
        .project
        .execute(
            TrackAction::AddTrack {
                track: Track::new(TrackId(2), "Keys"),
            }
            .into(),
        )
        .unwrap();
    signal_on_live(&engine, 2, &patch, live);
    engine
        .project
        .execute_all(vec![
            ProjectAction::Mixer(MixerAction::SetInput {
                id: TrackId(2),
                input: Some(Input::Midi {
                    device: Some(mixer::VIRTUAL_KEYBOARD),
                    channel: None,
                }),
                port: None,
            }),
            ProjectAction::Mixer(MixerAction::SetMonitoring {
                id: TrackId(2),
                monitoring: Monitoring::Auto,
            }),
            ProjectAction::Mixer(MixerAction::SetRecordArm {
                id: TrackId(2),
                armed: true,
            }),
        ])
        .unwrap();
    // The patch loads on its own thread: blocks until it sounds.
    let mut audio: Vec<f32> = Vec::new();
    let block = |engine: &Engine, into: &mut Vec<f32>| {
        let mut samples = Vec::new();
        engine.render_into(u64::from(BLOCK), &mut samples).unwrap();
        into.extend(samples);
    };
    // Each key lands where the ports' stamping rule puts it: a note
    // played `d` after the clock read at a block's render is `d` into the
    // next block. Keys are played at a block's render, so on its start.
    let mut keys = Vec::new();
    let mut now_us = 0u64;
    let mut frame = 0usize;
    let render = |engine: &Engine, audio: &mut Vec<f32>, now_us: &mut u64, frame: &mut usize| {
        *now_us += u64::from(BLOCK) * 1_000_000 / u64::from(RATE);
        clock.set(*now_us);
        block(engine, audio);
        *frame += BLOCK as usize;
    };
    // Warm: the first note until the patch answers it.
    let mut warm = 0;
    loop {
        key(&engine, 60, 90, true);
        for _ in 0..8 {
            render(&engine, &mut audio, &mut now_us, &mut frame);
        }
        key(&engine, 60, 90, false);
        for _ in 0..200 {
            render(&engine, &mut audio, &mut now_us, &mut frame);
        }
        if audio.iter().any(|s| *s != 0.0) || warm > 50 {
            break;
        }
        warm += 1;
    }
    audio.clear();
    let started = frame;
    // The phrase's notes at its grid frames from here (in blocks). The
    // keyboard plays no CC: CC1 sits at 0, every level scaled alike.
    let blocks_per = |qn: f64| (qn * QN as f64 / f64::from(BLOCK)).round() as usize;
    let mut events: Vec<(usize, u8, u8, bool)> = Vec::new();
    for (pitch, start, length, velocity) in PHRASE {
        events.push((blocks_per(start), pitch, velocity, true));
        events.push((blocks_per(start + length), pitch, velocity, false));
    }
    events.sort_by_key(|e| e.0);
    for b in 0..blocks_per(9.0) {
        for (_, pitch, velocity, on) in events.iter().filter(|e| e.0 == b) {
            key(&engine, *pitch, *velocity, *on);
            if *on {
                keys.push(frame - started);
            }
        }
        render(&engine, &mut audio, &mut now_us, &mut frame);
    }
    let (starts, arrivals) = (legato::transition_starts(&audio), legato::arrivals(&audio));
    assert_eq!(arrivals.len(), 3, "{arrivals:?}");
    let heard: Vec<_> = keys
        .iter()
        .skip(1)
        .zip(&starts)
        .zip(&arrivals)
        .map(|((key, start), arrival)| (*key, *start, *arrival))
        .collect();
    for (key, start, arrival) in &heard {
        println!(
            "Session, live ({}): key at {:>6.1} ms, transition starts {:>+5.1} ms, arrives {:>+5.1} ms",
            live.unwrap_or("default"),
            ms(*key as i64),
            ms(*start as i64 - *key as i64),
            ms(*arrival as i64 - *key as i64)
        );
    }
    heard
}

/// Each transition starts at its key and arrives `ms` after it.
fn assert_arrives_after_its_key(heard: &[(usize, usize, usize)], ms: u32) {
    let length = ms as usize * RATE as usize / 1000;
    for (key, start, arrival) in heard {
        assert!(start.abs_diff(*key) <= 48, "the transition starts at the key: {start} for {key}");
        assert!(
            arrival.abs_diff(key + length) <= 1,
            "arrives {ms} ms after the key: {arrival} for {key}"
        );
    }
}

#[test]
fn the_same_phrase_played_live_on_the_keyboard_plays_the_live_version() {
    assert_arrives_after_its_key(&played_on_the_keyboard(None), LIVE_TRANSITION_MS);
}

/// Signal saved with its own live transition length plays the keyboard's
/// transitions at that length, not the patch's.
#[test]
fn an_instance_saved_with_its_own_live_transition_plays_the_keyboard_at_it() {
    assert_arrives_after_its_key(&played_on_the_keyboard(Some("on transition 90")), 90);
}

/// Signal saved with the live version off plays the keyboard as the
/// timeline: each transition its full length after the key.
#[test]
fn an_instance_saved_with_the_live_version_off_plays_the_keyboard_reactively() {
    let live = LIVE_TRANSITION_MS as usize * RATE as usize / 1000;
    for (key, _, arrival) in played_on_the_keyboard(Some("off")) {
        assert!(arrival - key > 2 * live, "late: {} ms after the key", ms((arrival - key) as i64));
    }
}

/// Playing along: the phrase on Signal's timeline, and the same phrase an
/// octave up on the keyboard into the same instance while it plays, a
/// quarter of a second behind. The timeline still lands every transition on its grid; each
/// key plays the live version, arriving its live length after the key.
#[test]
fn keys_played_along_with_the_timeline_play_live_while_the_timeline_stays_on_its_grid() {
    let patch = patch();
    let engine = ready(&patch);
    let clock = Clock::manual(0);
    let ports = Arc::new(Computer::new().ports("signal clap tests", clock.clone()).unwrap());
    engine.open_midi(ports);
    // Monitored while it plays (Auto is tape-style: off while playing).
    engine
        .project
        .execute_all(vec![
            ProjectAction::Mixer(MixerAction::SetInput {
                id: TrackId(1),
                input: Some(Input::Midi {
                    device: Some(mixer::VIRTUAL_KEYBOARD),
                    channel: None,
                }),
                port: None,
            }),
            ProjectAction::Mixer(MixerAction::SetMonitoring {
                id: TrackId(1),
                monitoring: Monitoring::On,
            }),
            ProjectAction::Mixer(MixerAction::SetRecordArm {
                id: TrackId(1),
                armed: true,
            }),
        ])
        .unwrap();
    let blocks_per = |qn: f64| (qn * QN as f64 / f64::from(BLOCK)).round() as usize;
    let mut events: Vec<(usize, u8, u8, bool)> = Vec::new();
    for (pitch, start, length, velocity) in PHRASE {
        events.push((blocks_per(start + 0.5), pitch + 12, velocity, true));
        events.push((blocks_per(start + 0.5 + length), pitch + 12, velocity, false));
    }
    events.sort_by_key(|e| e.0);
    let _ = engine.transport.execute(TransportAction::Stop);
    engine.transport.execute(TransportAction::Seek { seconds: 0.0 }).unwrap();
    engine.transport.execute(TransportAction::Play).unwrap();
    let (mut audio, mut keys, mut now_us) = (Vec::new(), Vec::new(), 0u64);
    for b in 0..blocks_per(9.0) {
        for (_, pitch, velocity, on) in events.iter().filter(|e| e.0 == b) {
            key(&engine, *pitch, *velocity, *on);
            if *on {
                keys.push(b * BLOCK as usize);
            }
        }
        now_us += u64::from(BLOCK) * 1_000_000 / u64::from(RATE);
        clock.set(now_us);
        let mut samples = Vec::new();
        engine.render_into(u64::from(BLOCK), &mut samples).unwrap();
        audio.extend(samples);
    }
    // Each in its own window (the timeline's tone runs up to 333 ms before
    // its note, a key's 40 ms after it: they never overlap): the detector
    // reads spikes against the loudest, and the keyboard plays no CC1, so
    // its notes are quieter than the timeline's.
    let within =
        |from: usize, to: usize| -> Vec<usize> { legato::arrivals(&audio[from * 2..to * 2]).into_iter().map(|a| from + a).collect() };
    let length = LIVE_TRANSITION_MS as usize * RATE as usize / 1000;
    for (grid, key) in grid().into_iter().zip(keys.iter().skip(1)) {
        let timeline = within(grid - 4 * QN / 5, grid + QN / 5);
        let live = within(*key, key + 2 * QN / 5);
        println!(
            "Session, played along: the timeline's arrives {:?} ms from its note, the key's {:?} ms from the key",
            timeline.iter().map(|a| ms(*a as i64 - grid as i64)).collect::<Vec<_>>(),
            live.iter().map(|a| ms(*a as i64 - *key as i64)).collect::<Vec<_>>()
        );
        assert_eq!(timeline.len(), 1, "one timeline transition before {grid}: {timeline:?}");
        assert!(timeline[0].abs_diff(grid) <= 1, "on its grid: {timeline:?} for {grid}");
        assert_eq!(live.len(), 1, "one live transition after {key}: {live:?}");
        assert!(
            live[0].abs_diff(key + length) <= 1,
            "its live length after the key: {live:?} for {key}"
        );
    }
}

/// Signal's rig after the sampler: a program change on the track switches
/// patch from its frame on (the slow transition before it at full level,
/// the fast ones after it 20 dB down), and a render that starts after it
/// plays the new patch from its first frame.
#[test]
fn a_program_change_on_the_timeline_switches_signals_patch_from_its_frame() {
    switches_at_the_third_quarter(|engine| phrase_track_with(engine, &[(3.0, 1)]));
}

/// The same asked for by name (#1145): a patch change item at the third
/// quarter, the plug-in's program named on its track.
#[test]
fn a_patch_change_switches_signal_the_plug_in_to_the_program_its_track_names() {
    switches_at_the_third_quarter(|engine| {
        phrase_track(engine);
        let map = note_map::NoteMap {
            programs: vec![note_map::ProgramName {
                name: "Verse quiet".into(),
                program: 1,
                ..note_map::ProgramName::default()
            }],
            ..note_map::NoteMap::default()
        };
        let named = note_map::NoteMapAction::SetNoteNames {
            owner: note_map::MapOwner::Track(TrackId(1)),
            map,
        };
        let change = |id, sound: &str, qn: f64| ItemAction::AddItem {
            item: patch_change::PatchChange::of(sound).item(ItemId(id), TrackId(1), qn * 0.5, 0.5),
        };
        engine
            .project
            .execute_all(vec![
                named.into(),
                change(900, "Verse quiet", 3.0).into(),
                // Not a sound this rig has: nothing plays, nothing moves.
                change(901, "No Such Sound", 3.5).into(),
            ])
            .unwrap();
    });
}

fn switches_at_the_third_quarter(switch: impl Fn(&Engine)) {
    let patch = patch();
    let folder = patch.spec.parent().expect("the patch's folder").to_path_buf();
    let quiet = |name: &str, db: f32| {
        (
            name.to_owned(),
            signal::Chain::serial(name, vec![signal::Block::signal("gain", "gain").param("gain", db)]),
        )
    };
    let rig = signal::Patches {
        patches: vec![quiet("clean", 0.0), quiet("quiet", -20.0)],
        playing: "clean".into(),
    };
    std::fs::write(folder.join("rig.json"), serde_json::to_string(&rig).unwrap()).unwrap();
    let file = folder.join("patch.styx");
    std::fs::write(
        &file,
        format!("spec \"{}\"\nrig \"{}\"\n", patch.spec.display(), folder.join("rig.json").display()),
    )
    .unwrap();
    let engine = engine();
    switch(&engine);
    signal_on(
        &engine,
        1,
        &Patch {
            _folder: tempfile::tempdir().unwrap(),
            spec: file,
        },
    );
    engine.report();
    // Each transition's spike, read at its own grid frame (the switch takes
    // the later ones 20 dB down, below the detector's relative threshold).
    let level = |audio: &[f32], grid: usize| {
        (grid.saturating_sub(4)..grid + 4)
            .map(|frame| -audio[frame * 2])
            .fold(0.0f32, f32::max)
    };
    let mut heard = Vec::new();
    for _ in 0..50 {
        heard = render_from(&engine, 0, 9 * QN);
        if !legato::arrivals(&heard).is_empty() {
            heard = render_from(&engine, 0, 9 * QN);
            break;
        }
    }
    let levels: Vec<f32> = grid().iter().map(|g| level(&heard, *g)).collect();
    println!("Session, rig: each transition's arrival {levels:?} (the switch to -20 dB at QN 3)");
    let (before, after) = (levels[0], levels[1]);
    assert!(before > 0.0 && after > 0.0, "every transition heard: {levels:?}");
    // The spikes' levels differ by velocity layer: the patch's 20 dB, within that.
    assert!(after < before * 0.2, "quieter after the switch: {levels:?}");
    // From after the switch: the new patch from the first frame.
    let from = 7 * QN / 2;
    let late = render_from(&engine, from, 9 * QN - from);
    let overlap = &heard[from * 2..];
    let worst = overlap.iter().zip(&late).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
    println!("Session, rig: a render from after the switch differs by {worst:e}");
    assert_eq!(worst, 0.0, "a start after the switch plays the patch switched to");
}

/// Effect tails at a start, through Session's engine: Signal with a delay
/// and a plate after the sampler. Offline, a render that starts inside
/// their tails (0.2 s after the last note) is the render from the top over
/// the overlap, sample for sample, while the setting is on (the rig is
/// replayed from the song's start); with `effect_tails off` nothing is
/// replayed (the rig rings on with whatever it held before the seek), and
/// the tails aren't the play-through's.
#[test]
fn a_start_inside_the_rigs_delay_and_reverb_hears_their_tails() {
    let render_with = |tails: &str| {
        let patch = patch();
        let folder = patch.spec.parent().expect("the patch's folder").to_path_buf();
        let chain = signal::Chain::serial(
            "ambience",
            vec![
                signal::Block::signal("delay", "delay")
                    .algorithm("clean")
                    .param("time", 375.0)
                    .param("mix", 0.5),
                signal::Block::signal("reverb", "reverb").algorithm("plate").param("mix", 0.3),
            ],
        );
        let rig = signal::Patches {
            patches: vec![("ambience".into(), chain)],
            playing: "ambience".into(),
        };
        std::fs::write(folder.join("rig.json"), serde_json::to_string(&rig).unwrap()).unwrap();
        let file = folder.join("patch.styx");
        std::fs::write(
            &file,
            format!(
                "spec \"{}\"\nrig \"{}\"\neffect_tails {tails}\n",
                patch.spec.display(),
                folder.join("rig.json").display()
            ),
        )
        .unwrap();
        let engine = engine();
        phrase_track(&engine);
        signal_on(
            &engine,
            1,
            &Patch {
                _folder: tempfile::tempdir().unwrap(),
                spec: file,
            },
        );
        engine.report();
        let length = 12 * QN;
        let mut top = Vec::new();
        for _ in 0..50 {
            top = render_from(&engine, 0, length);
            if !legato::arrivals(&top).is_empty() {
                top = render_from(&engine, 0, length);
                break;
            }
        }
        // The phrase ends at QN 8 (4 s): 0.2 s on, only the tails ring.
        let start = 4 * RATE as usize + RATE as usize / 5;
        let middle = render_from(&engine, start, length - start);
        let after = &top[start * 2..];
        let worst = after.iter().zip(&middle).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
        let level = |x: &[f32]| x.iter().fold(0.0f32, |p, s| p.max(s.abs()));
        (worst, level(after), level(&middle))
    };
    let (worst, tails, heard) = render_with("on");
    println!("Session, effect tails on: from inside the tails, largest difference {worst:e} (tails peak {tails:.4}, heard {heard:.4})");
    assert!(tails > 0.0, "the tails ring there");
    assert_eq!(worst, 0.0, "the tails, sample for sample");
    let (worst, tails, heard) = render_with("off");
    println!("Session, effect tails off: largest difference {worst:e} (tails peak {tails:.4}, heard {heard:.4})");
    assert!(
        worst > tails * 0.5,
        "off: no replay, the tails aren't the play-through's ({worst} against {tails})"
    );
}

/// Real time: what Session does with a sound card, on the null device's
/// clock (it plays nowhere and keeps a tape, `Config::tape_frames`), so
/// the plug-in sandbox runs live (its 3 ms deadline) and Signal its live
/// seek path (a worker, a fade). Signal plays the phrase panned hard left;
/// a reference click (a positive spike on every quarter note) plays from
/// an audio item panned hard right, so each transition's arrival is read
/// against the timeline itself, whatever block a command landed in.
mod real_time {
    use super::*;

    /// Two minutes of tape: room for every stretch heard again.
    const TAPE: usize = 120 * RATE as usize;

    struct Played {
        engine: Engine,
        heard: null_device::Heard,
        _patch: Patch,
        _clicks: tempfile::TempDir,
    }

    fn played() -> Played {
        test_plugins::binary("clap-host", "clap-scan");
        test_plugins::binary("sandboxed-plugin", "sandboxed-plugin");
        let engine = studio_parts::start(Config {
            output: Output::Null,
            block_frames: BLOCK,
            tape_frames: TAPE,
            ..Config::default()
        })
        .expect("the null output opens");
        crate::tests::host_and_find(&engine, vec![test_plugins::signal().to_path_buf()]);
        engine.transport.execute(TransportAction::SetMetronome { on: false }).unwrap();
        let _ = engine.transport.execute(TransportAction::Stop);
        let patch = patch();
        phrase_track(&engine);
        signal_on(&engine, 1, &patch);
        // The reference: a spike on every quarter note for 10 s.
        let clicks = tempfile::tempdir().unwrap();
        let path = clicks.path().join("clicks.wav");
        let mut writer = hound::WavWriter::create(
            &path,
            hound::WavSpec {
                channels: 1,
                sample_rate: RATE,
                bits_per_sample: 32,
                sample_format: hound::SampleFormat::Float,
            },
        )
        .unwrap();
        for n in 0..10 * RATE as usize {
            writer.write_sample(if n % QN == 0 { 0.9f32 } else { 0.0 }).unwrap();
        }
        writer.finalize().unwrap();
        let item = audio_item::AudioItem::new(path.display().to_string()).item(ItemId(2), TrackId(2), 0.0, 10.0);
        engine
            .project
            .execute_all(vec![
                TrackAction::AddTrack {
                    track: Track::new(TrackId(2), "Clicks"),
                }
                .into(),
                ItemAction::AddItem { item }.into(),
                ProjectAction::Mixer(MixerAction::SetPan {
                    id: mixer::StripId::Track(TrackId(1)),
                    pan: -1.0,
                }),
                ProjectAction::Mixer(MixerAction::SetPan {
                    id: mixer::StripId::Track(TrackId(2)),
                    pan: 1.0,
                }),
            ])
            .unwrap();
        engine.report();
        let heard = engine.device_heard().expect("the null output");
        Played {
            engine,
            heard,
            _patch: patch,
            _clicks: clicks,
        }
    }

    impl Played {
        /// Wait (in real time) until the device has played `frames` more.
        fn wait(&self, frames: usize) {
            let until = self.heard.frames() + frames as u64;
            while self.heard.frames() < until {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        }

        fn at(&self) -> usize {
            usize::try_from(self.heard.frames()).unwrap()
        }

        /// The tape from frame `from` to `to`: Signal (left, read by the
        /// detectors) and the clicks' frames (right).
        fn tape(&self, from: usize, to: usize) -> (Vec<f32>, Vec<usize>) {
            let (channels, tape) = self.heard.tape().expect("a tape");
            assert_eq!(channels, 2);
            let part = &tape[from * 2..to * 2];
            let signal: Vec<f32> = part.as_chunks::<2>().0.iter().flat_map(|f| [f[0], 0.0]).collect();
            let clicks = part
                .as_chunks::<2>()
                .0
                .iter()
                .enumerate()
                .filter(|(_, f)| f[1] > 0.5)
                .map(|(n, _)| n)
                .collect();
            (signal, clicks)
        }

        /// Stop, put the playhead at `frame`, and press Play a moment
        /// later, as a person does (the stopped blocks between are when
        /// Signal builds the start there: its cue).
        fn play_from(&self, frame: usize) {
            let _ = self.engine.transport.execute(TransportAction::Stop);
            self.engine
                .transport
                .execute(TransportAction::Seek {
                    seconds: frame as f64 / f64::from(RATE),
                })
                .unwrap();
            self.wait(RATE as usize / 3);
            self.engine.transport.execute(TransportAction::Play).unwrap();
        }
    }

    /// Each arrival against the click nearest it: (arrival, its offset in
    /// frames).
    fn against(arrivals: &[usize], clicks: &[usize]) -> Vec<(usize, i64)> {
        arrivals
            .iter()
            .map(|a| {
                let near = clicks.iter().min_by_key(|c| c.abs_diff(*a)).expect("a click");
                (*a, *a as i64 - *near as i64)
            })
            .collect()
    }

    #[test]
    #[ignore = "real time: plays about 30 s on the null device's clock"]
    fn played_in_real_time_every_transition_lands_on_the_click_through_starts_seeks_and_loop_wraps() {
        let played = played();
        // Warm: play the phrase until its three transitions sound.
        let mut ready = false;
        for _ in 0..6 {
            played.play_from(0);
            let from = played.at();
            played.wait(9 * QN);
            let (signal, _) = played.tape(from, played.at());
            if legato::arrivals(&signal).len() == 3 {
                ready = true;
                break;
            }
        }
        assert!(ready, "Signal played the phrase in real time");
        let mut report = Vec::new();
        // Each stretch is played and its arrivals read against the clicks.
        // A block the sandbox passed dry (its plug-in answered after the
        // deadline: this machine busy) loses that block's sound whatever
        // the plug-in did, so a stretch that's wrong with blocks lost is
        // played again (reported), up to five times. Wrong with none lost
        // is wrong.
        let hear = |report: &mut Vec<String>, what: &str, start: &dyn Fn(&Played), frames: usize, expect: usize| -> Vec<f32> {
            let late = || played.engine.late_answers().unwrap_or(0);
            for attempt in 1..=5 {
                let before = late();
                start(&played);
                let from = played.at();
                played.wait(frames);
                let (signal, clicks) = played.tape(from, played.at());
                let dry = late() - before;
                let arrivals = legato::arrivals(&signal);
                let found = against(&arrivals, &clicks);
                let right = arrivals.len() == expect && found.iter().all(|(_, off)| off.abs() <= 1);
                if right || dry == 0 {
                    for (_, off) in &found {
                        report.push(format!("Session, real time, {what}: arrives {:>+5.1} ms from its click", ms(*off)));
                    }
                    assert_eq!(arrivals.len(), expect, "{what}: {arrivals:?}");
                    for (arrival, off) in found {
                        assert!(off.abs() <= 1, "{what}: the arrival at {arrival} is {off} frames from its click");
                    }
                    return signal;
                }
                let line = format!(
                    "Session, real time, {what}: heard again ({dry} blocks passed dry, {} arrivals, attempt {attempt})",
                    arrivals.len()
                );
                eprintln!("{line}");
                report.push(line);
            }
            panic!("{what}: every attempt lost blocks to late answers: this machine is too busy to measure");
        };
        let seconds = |frames: usize| frames as f64 / f64::from(RATE);

        // From the top.
        hear(&mut report, "from the top", &|p| p.play_from(0), 9 * QN, 3);

        // From inside the slow transition (cued while stopped).
        let slow = grid()[0];
        let signal = hear(
            &mut report,
            "from inside the slow transition",
            &|p| p.play_from(slow - 6_000),
            9 * QN - slow + 6_000,
            3,
        );
        let first = signal.iter().step_by(2).position(|s| *s != 0.0).unwrap_or(usize::MAX);
        report.push(format!(
            "Session, real time, from inside the slow transition: first sound {:.1} ms after the start's block",
            ms(first as i64)
        ));

        // A seek while playing, into the fast transition 50 ms before QN 4,
        // as a person makes it (the engine's path). Unrolled, the start
        // would be built on the worker 150 ms ahead (`SeekPolicy::live`)
        // and QN 4's arrival, inside those 150 ms, lost; the project's seek
        // pre-roll (150 ms) stops, lands and plays after it, so Signal
        // builds the place as from a stop, and both QN 4 and QN 6 land.
        let seek = |p: &Played| {
            p.play_from(0);
            p.wait(QN / 2);
            p.engine
                .move_transport(TransportAction::Seek {
                    seconds: seconds(grid()[1] - 2_400),
                })
                .unwrap();
        };
        hear(&mut report, "after a seek while playing, pre-rolled (QN 4 and 6)", &seek, 5 * QN, 2);
        played.engine.wait_for_preroll();

        // Loop wraps: QN 3 to 5, three passes.
        played
            .engine
            .move_transport(TransportAction::SetLoopRange {
                start: seconds(3 * QN),
                end: seconds(5 * QN),
            })
            .unwrap();
        played.engine.move_transport(TransportAction::SetLooping { on: true }).unwrap();
        hear(&mut report, "three loop passes", &|p| p.play_from(3 * QN), 3 * 2 * QN, 3);

        // A loop whose wrap lands on an arrival: QN 4 to 6. Each wrap jumps
        // back to a long replay; Signal has the loop's start built during
        // the pass (the host's loop, per block), so QN 4's transition
        // lands on every wrap.
        played
            .engine
            .move_transport(TransportAction::SetLoopRange {
                start: seconds(4 * QN),
                end: seconds(6 * QN),
            })
            .unwrap();
        hear(
            &mut report,
            "three passes of a loop that wraps onto an arrival",
            &|p| p.play_from(4 * QN),
            3 * 2 * QN,
            3,
        );
        let _ = played.engine.transport.execute(TransportAction::Stop);
        for line in &report {
            println!("{line}");
        }
        let times = played.heard.times().summary();
        println!("Session, real time: blocks {times:?}");
    }

    /// Played along in real time: the phrase on Signal's timeline and the
    /// same phrase an octave up on the virtual keyboard into the same
    /// instance, a quarter of a second behind each note, sent as the device
    /// plays. The timeline lands on its clicks; each key's transition is
    /// the live version's, 40 ms from where it starts to where it arrives.
    #[test]
    #[ignore = "real time: plays about 30 s on the null device's clock"]
    fn played_along_in_real_time_the_keys_play_the_live_version_and_the_timeline_its_clicks() {
        let played = played();
        let ports = Arc::new(Computer::new().ports("signal clap tests", midi_ports::Clock::monotonic()).unwrap());
        played.engine.open_midi(ports);
        played
            .engine
            .project
            .execute_all(vec![
                ProjectAction::Mixer(MixerAction::SetInput {
                    id: TrackId(1),
                    input: Some(Input::Midi {
                        device: Some(mixer::VIRTUAL_KEYBOARD),
                        channel: None,
                    }),
                    port: None,
                }),
                ProjectAction::Mixer(MixerAction::SetMonitoring {
                    id: TrackId(1),
                    monitoring: Monitoring::On,
                }),
                ProjectAction::Mixer(MixerAction::SetRecordArm {
                    id: TrackId(1),
                    armed: true,
                }),
            ])
            .unwrap();
        let behind = QN / 2;
        let mut keys: Vec<(usize, u8, u8, bool)> = Vec::new();
        for (pitch, start, length, velocity) in PHRASE {
            let at = |qn: f64| (qn * QN as f64).round() as usize + behind;
            keys.push((at(start), pitch + 12, velocity, true));
            keys.push((at(start + length), pitch + 12, velocity, false));
        }
        keys.sort_by_key(|k| k.0);
        // One pass: the keys sent at their frames as the device plays; the
        // tape, the clicks, where each key-on was sent, and blocks passed dry.
        let pass = || {
            let late = || played.engine.late_answers().unwrap_or(0);
            let before = late();
            played.play_from(0);
            let from = played.at();
            let mut sent = Vec::new();
            for (at, pitch, velocity, on) in &keys {
                while played.at() < from + at {
                    std::thread::sleep(std::time::Duration::from_millis(1));
                }
                key(&played.engine, *pitch, *velocity, *on);
                if *on {
                    sent.push(played.at() - from);
                }
            }
            played.wait(9 * QN - (played.at() - from).min(9 * QN));
            let (signal, clicks) = played.tape(from, played.at());
            (signal, clicks, sent, late() - before)
        };
        let length = LIVE_TRANSITION_MS as usize * RATE as usize / 1000;
        let mut report = Vec::new();
        let mut right = false;
        for attempt in 1..=6 {
            let (signal, clicks, sent, dry) = pass();
            let within = |from: usize, to: usize| -> (Vec<usize>, Vec<usize>) {
                let part = &signal[from * 2..to.min(signal.len() / 2) * 2];
                let shift = |v: Vec<usize>| v.into_iter().map(|a| from + a).collect();
                (shift(legato::transition_starts(part)), shift(legato::arrivals(part)))
            };
            let mut lines = Vec::new();
            let mut ok = true;
            for (grid, sent) in grid().into_iter().zip(sent.iter().skip(1)) {
                let (_, timeline) = within(grid - 4 * QN / 5, grid + QN / 5);
                let (starts, live) = within(grid + behind, grid + behind + 2 * QN / 5);
                let click = clicks.iter().min_by_key(|c| c.abs_diff(grid)).copied().unwrap_or(grid);
                match (timeline.as_slice(), starts.as_slice(), live.as_slice()) {
                    ([t], [s], [a]) => {
                        lines.push(format!(
                            "Session, real time, played along: the timeline's arrives {:>+5.1} ms from its click; the key's starts {:>+5.1} ms after it was sent and arrives {:>5.1} ms after it starts",
                            ms(*t as i64 - click as i64),
                            ms(*s as i64 - *sent as i64),
                            ms(*a as i64 - *s as i64)
                        ));
                        ok &= t.abs_diff(click) <= 1 && (a - s).abs_diff(length) <= 2 * RATE as usize / 1000;
                    }
                    _ => {
                        lines.push(format!("Session, real time, played along: at {grid} heard timeline {timeline:?}, key starts {starts:?}, arrivals {live:?}"));
                        ok = false;
                    }
                }
            }
            report.extend(lines);
            if ok {
                right = true;
                break;
            }
            report.push(format!(
                "Session, real time, played along: heard again ({dry} blocks passed dry, attempt {attempt})"
            ));
        }
        let _ = played.engine.transport.execute(TransportAction::Stop);
        for line in &report {
            println!("{line}");
        }
        assert!(right, "played along in real time: {report:#?}");
    }
}

/// The Session half of the null test against REAPER (`docs/specs/clap-timeline-notes.md`,
/// "Session against REAPER"): into `SIGNAL_NULL_DIR`, the proof patch
/// (`patch/`), and Signal playing the phrase with no controller (CC1 at the
/// sampler's default, as the virtual keyboard can send none):
/// - `session-bounce.wav`: from the track's timeline, as Session bounces it
///   (the playback version);
/// - `session-keys.wav`: the same notes played live on the virtual keyboard,
///   each on its exact frame (blocks of 240 put every note on a block's
///   start), as a host without the timeline extension sends them.
#[test]
#[ignore = "writes the Session half of the REAPER null test into SIGNAL_NULL_DIR"]
fn reaper_null_session_half() {
    let out = std::path::PathBuf::from(std::env::var("SIGNAL_NULL_DIR").expect("SIGNAL_NULL_DIR names the folder"));
    let written = legato::write(&out.join("patch")).expect("the proof patch writes");
    let patch = Patch {
        _folder: tempfile::tempdir().unwrap(),
        spec: written.spec,
    };
    let frames = 9 * QN;

    // From the timeline: warmed until the patch answers, then from the top.
    let engine = engine_with_blocks(BLOCK);
    phrase_track_shaped(&engine, &[], None);
    signal_on(&engine, 1, &patch);
    engine.report();
    let mut bounce = Vec::new();
    for _ in 0..50 {
        bounce = render_wav(&engine, frames);
        if legato::arrivals(&samples(&bounce)).len() == 3 {
            break;
        }
    }
    assert_eq!(legato::arrivals(&samples(&bounce)).len(), 3, "the bounce plays the phrase");
    std::fs::write(out.join("session-bounce.wav"), &bounce).unwrap();
    drop(engine);

    // On the keyboard, stopped: every note on a block's start.
    const KEYS_BLOCK: u32 = 240;
    let engine = engine_with_blocks(KEYS_BLOCK);
    let _ = engine.transport.execute(TransportAction::Stop);
    let clock = Clock::manual(0);
    engine.open_midi(Arc::new(Computer::new().ports("signal clap tests", clock.clone()).unwrap()));
    engine
        .project
        .execute(
            TrackAction::AddTrack {
                track: Track::new(TrackId(2), "Keys"),
            }
            .into(),
        )
        .unwrap();
    signal_on(&engine, 2, &patch);
    engine
        .project
        .execute_all(vec![
            ProjectAction::Mixer(MixerAction::SetInput {
                id: TrackId(2),
                input: Some(Input::Midi {
                    device: Some(mixer::VIRTUAL_KEYBOARD),
                    channel: None,
                }),
                port: None,
            }),
            ProjectAction::Mixer(MixerAction::SetMonitoring {
                id: TrackId(2),
                monitoring: Monitoring::On,
            }),
            ProjectAction::Mixer(MixerAction::SetRecordArm {
                id: TrackId(2),
                armed: true,
            }),
        ])
        .unwrap();
    let mut now_us = 0u64;
    let mut block = |engine: &Engine| -> Vec<f32> {
        now_us += u64::from(KEYS_BLOCK) * 1_000_000 / u64::from(RATE);
        clock.set(now_us);
        let mut samples = Vec::new();
        engine.render_into(u64::from(KEYS_BLOCK), &mut samples).unwrap();
        samples
    };
    // Warm: a key until the patch answers, then silence to let it ring out.
    for _ in 0..60 {
        key(&engine, 60, 90, true);
        let heard: Vec<f32> = (0..20).flat_map(|_| block(&engine)).collect();
        key(&engine, 60, 90, false);
        for _ in 0..800 {
            block(&engine);
        }
        if heard.iter().any(|s| *s != 0.0) {
            break;
        }
    }
    let at = |qn: f64| (qn * QN as f64).round() as usize / KEYS_BLOCK as usize;
    let mut events: Vec<(usize, u8, u8, bool)> = Vec::new();
    for (pitch, start, length, velocity) in PHRASE {
        events.push((at(start), pitch, velocity, true));
        events.push((at(start + length), pitch, velocity, false));
    }
    let mut keys: Vec<f32> = Vec::with_capacity(frames * 2);
    for b in 0..frames / KEYS_BLOCK as usize {
        for (_, pitch, velocity, on) in events.iter().filter(|e| e.0 == b) {
            key(&engine, *pitch, *velocity, *on);
        }
        keys.extend(block(&engine));
    }
    assert_eq!(legato::arrivals(&keys).len(), 3, "the keys play the phrase");
    let spec = hound::WavSpec {
        channels: 2,
        sample_rate: RATE,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create(out.join("session-keys.wav"), spec).unwrap();
    for sample in keys {
        writer.write_sample(sample).unwrap();
    }
    writer.finalize().unwrap();
}
