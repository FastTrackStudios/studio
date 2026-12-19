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
use midi_ports::{Clock, MidiPorts};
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
    test_plugins::binary("clap-host", "clap-scan");
    test_plugins::binary("sandboxed-plugin", "sandboxed-plugin");
    let config = Config {
        output: Output::Offline,
        block_frames: BLOCK,
        ..Config::default()
    };
    let engine = studio_parts::start(Config {
        transport: super::already_playing(&config),
        ..config
    })
    .expect("the offline output always opens");
    engine.host_plugins(vec![test_plugins::signal().to_path_buf()]);
    engine.transport.execute(TransportAction::SetMetronome { on: false }).unwrap();
    engine
}

/// Signal on track `track`, playing `patch` (named in its saved state, as
/// a project keeps it).
fn signal_on(engine: &Engine, track: u64, patch: &Patch) {
    use base64::Engine as _;
    let processor = plugin_host::PluginId::parse(&format!("clap:{}", test_plugins::SIGNAL)).expect("format:id");
    let mut block = signal::Block::new(
        (track * 10).to_string(),
        signal::BlockKind::from_processor(&processor, String::new()),
    );
    block.state = Some(base64::engine::general_purpose::STANDARD.encode(test_plugins::signal_state(&patch.spec)));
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
    let mut content = MidiItem::new();
    let tick = |qn: f64| (qn * Q as f64).round() as i64;
    for (i, (pitch, start, length, velocity)) in PHRASE.iter().enumerate() {
        content
            .notes
            .insert(NoteId(i as u64), Note::new(tick(*start), tick(*length), *pitch, *velocity));
    }
    content.events.insert(
        EventId(1),
        Event {
            at: 0,
            body: Body::Channel {
                channel: 0,
                message: Message::Controller { controller: 1, value: 100 },
                shape: CurveShape::default(),
            },
        },
    );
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
    let engine = engine();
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

#[test]
fn the_same_phrase_played_live_on_the_keyboard_plays_the_live_version() {
    let patch = patch();
    let engine = engine();
    let _ = engine.transport.execute(TransportAction::Stop);
    let clock = Clock::manual(0);
    let ports = Arc::new(MidiPorts::new("signal clap tests", clock.clone()).expect("the MIDI driver answers"));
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
    let live = LIVE_TRANSITION_MS as usize * RATE as usize / 1000;
    assert_eq!(arrivals.len(), 3, "{arrivals:?}");
    for ((key, start), arrival) in keys.iter().skip(1).zip(&starts).zip(&arrivals) {
        println!(
            "Session, live: key at {:>6.1} ms, transition starts {:>+5.1} ms, arrives {:>+5.1} ms",
            ms(*key as i64),
            ms(*start as i64 - *key as i64),
            ms(*arrival as i64 - *key as i64)
        );
        assert!(start.abs_diff(*key) <= 48, "the transition starts at the key: {start} for {key}");
        assert!(
            arrival.abs_diff(key + live) <= 1,
            "arrives its live length after the key: {arrival} for {key}"
        );
    }
}
