//! A session showing `timeline-notes.draft/1` at work, to open in Session: a
//! legato phrase on a real library's patch, played by Signal's CLAP from
//! its track's timeline, and the same phrase played live on the virtual
//! keyboard, each rendered beside the MIDI (`docs/specs/clap-timeline-notes.md`).
//!
//! ```text
//! cargo run -p studio-engine --example timeline_notes_demo -- <new session folder> <patch file>
//! ```
//!
//! The patch file is Signal's (`apps/signal/clap/src/patch.rs`), e.g. the
//! Cinematic Studio Strings 1st Violins. The session holds:
//!
//! 1. **Phrase (timeline)**: the MIDI, on Signal.
//! 2. **Keys (live)**: Signal again, its input the virtual keyboard.
//! 3. **Rendered: timeline**: what track 1 plays, rendered.
//! 4. **Rendered: live**: the phrase played on the keyboard into track 2.
//!
//! Each render is normalized to a 0.9 peak, for the eye.

#[path = "../tests/studio_parts/mod.rs"]
mod studio_parts;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use audio_item::AudioItem;
use item::{ItemAction, ItemId};
use midi_item::{Body, CurveShape, Event, EventId, Message, MidiItem, Note, NoteId, TICKS_PER_QUARTER as Q};
use midi_ports::{Clock, MidiPorts};
use mixer::{Input, MixerAction, Monitoring};
use project::{Project, ProjectAction};
use studio_engine::{Config, Engine, Output};
use track::{Track, TrackAction, TrackId};
use transport::{Transport, TransportAction};

const RATE: u32 = 48_000;
const BLOCK: u32 = 512;
/// 120 bpm.
const QN: usize = RATE as usize / 2;

/// A legato line in steps of two semitones at most (live joins no wider),
/// slow and fast transitions in turn: (pitch, start QN, length QN, velocity).
const PHRASE: [(u8, f64, f64, u8); 8] = [
    (74, 0.0, 2.1, 90),
    (76, 2.0, 2.1, 40),
    (78, 4.0, 2.1, 110),
    (79, 6.0, 2.1, 40),
    (81, 8.0, 2.1, 110),
    (79, 10.0, 2.1, 50),
    (78, 12.0, 2.1, 100),
    (76, 14.0, 4.0, 45),
];
const LENGTH_QN: usize = 20;

fn signal_on(engine: &Engine, track: u64, patch: &Path) {
    use base64::Engine as _;
    let processor = plugin_host::PluginId::parse(&format!("clap:{}", test_plugins::SIGNAL)).expect("format:id");
    let mut block = signal::Block::new(
        (track * 10).to_string(),
        signal::BlockKind::from_processor(&processor, String::new()),
    );
    block.name = "Signal".into();
    block.state = Some(base64::engine::general_purpose::STANDARD.encode(test_plugins::signal_state(patch)));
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
        .expect("Signal on the track");
}

fn render(engine: &Engine, frames: usize) -> Vec<f32> {
    let wav = engine.render_wav(frames as u64).expect("a render");
    let mut reader = hound::WavReader::new(std::io::Cursor::new(wav)).expect("a WAV file");
    reader.samples::<f32>().map(|s| s.expect("a sample")).collect()
}

/// `audio` at a peak of 0.9: the renders are quiet (the keyboard sends no
/// CC1), and a waveform is read for its shape and its timing.
fn write_wav(path: &Path, audio: &[f32]) {
    let peak = audio.iter().fold(0.0f32, |p, s| p.max(s.abs())).max(1e-9);
    let audio: Vec<f32> = audio.iter().map(|s| s * 0.9 / peak).collect();
    let spec = hound::WavSpec {
        channels: 2,
        sample_rate: RATE,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create(path, spec).expect("the WAV opens");
    for s in &audio {
        writer.write_sample(*s).expect("a sample");
    }
    writer.finalize().expect("the WAV closes");
}

fn key(engine: &Engine, note: u8, velocity: u8, on: bool) {
    let body: action_call::Value = serde_json::from_value(serde_json::json!({
        "action": "midi_device.virtual_note", "note": note, "velocity": velocity, "channel": 1, "on": on,
    }))
    .expect("an object");
    engine
        .run(actions::Request {
            by: session::Author::LOCAL,
            action: actions::Action::from_value(body).expect("an action"),
        })
        .expect("played");
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let [_, folder, patch, ..] = args.as_slice() else {
        eprintln!("usage: timeline_notes_demo <new session folder> <patch file>");
        std::process::exit(2);
    };
    let (folder, patch) = (PathBuf::from(folder), PathBuf::from(patch));
    test_plugins::binary("clap-host", "clap-scan");
    test_plugins::binary("sandboxed-plugin", "sandboxed-plugin");
    let engine = studio_parts::start(Config {
        output: Output::Offline,
        block_frames: BLOCK,
        ..Config::default()
    })
    .expect("offline");
    engine.host_plugins(vec![test_plugins::signal().to_path_buf()]);
    engine.new_session(&folder).expect("a new session");
    engine
        .transport
        .execute(TransportAction::SetMetronome { on: false })
        .expect("metronome off");

    // 1: the phrase, on Signal.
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
                message: Message::Controller { controller: 1, value: 90 },
                shape: CurveShape::default(),
            },
        },
    );
    let seconds = LENGTH_QN as f64 * QN as f64 / f64::from(RATE);
    engine
        .project
        .execute_all(vec![
            TrackAction::AddTrack {
                track: Track::new(TrackId(1), "Phrase (timeline)"),
            }
            .into(),
            ItemAction::AddItem {
                item: content.item(ItemId(1), TrackId(1), 0.0, seconds),
            }
            .into(),
            TrackAction::AddTrack {
                track: Track::new(TrackId(2), "Keys (live)"),
            }
            .into(),
        ])
        .expect("the tracks");
    signal_on(&engine, 1, &patch);
    signal_on(&engine, 2, &patch);
    engine.report();

    // The timeline, rendered once Signal has its patch and its timeline.
    let frames = LENGTH_QN * QN;
    let mut played = Vec::new();
    for _ in 0..200 {
        let _ = engine.transport.execute(TransportAction::Stop);
        engine.transport.execute(TransportAction::Seek { seconds: 0.0 }).expect("seek");
        engine.transport.execute(TransportAction::Play).expect("play");
        played = render(&engine, frames);
        if played.iter().any(|s| s.abs() > 1e-4) {
            // Once more, now that every sample is warm.
            let _ = engine.transport.execute(TransportAction::Stop);
            engine.transport.execute(TransportAction::Seek { seconds: 0.0 }).expect("seek");
            engine.transport.execute(TransportAction::Play).expect("play");
            played = render(&engine, frames);
            break;
        }
    }
    let _ = engine.transport.execute(TransportAction::Stop);

    // 2: the phrase on the keyboard into the armed, monitored track.
    let clock = Clock::manual(0);
    engine.open_midi(Arc::new(
        MidiPorts::new("timeline notes demo", clock.clone()).expect("the MIDI driver answers"),
    ));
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
        .expect("the keyboard track");
    let mut now_us = 0u64;
    let mut block = |engine: &Engine, into: &mut Vec<f32>| {
        now_us += u64::from(BLOCK) * 1_000_000 / u64::from(RATE);
        clock.set(now_us);
        let mut samples = Vec::new();
        engine.render_into(u64::from(BLOCK), &mut samples).expect("a block");
        into.extend(samples);
    };
    let mut warm = Vec::new();
    for (pitch, ..) in PHRASE {
        key(&engine, pitch, 90, true);
        for _ in 0..40 {
            block(&engine, &mut warm);
        }
        key(&engine, pitch, 90, false);
        for _ in 0..200 {
            block(&engine, &mut warm);
        }
    }
    let blocks_at = |qn: f64| (qn * QN as f64 / f64::from(BLOCK)).round() as usize;
    let mut live = Vec::new();
    for b in 0..frames / BLOCK as usize {
        for (pitch, start, length, velocity) in PHRASE {
            if blocks_at(start) == b {
                key(&engine, pitch, velocity, true);
            }
            if blocks_at(start + length) == b {
                key(&engine, pitch, velocity, false);
            }
        }
        block(&engine, &mut live);
    }
    engine
        .project
        .execute(ProjectAction::Mixer(MixerAction::SetRecordArm {
            id: TrackId(2),
            armed: false,
        }))
        .expect("disarmed");

    // 3 and 4: the renders, beside the MIDI.
    let media = folder.join("Media");
    std::fs::create_dir_all(&media).expect("Media");
    write_wav(&media.join("timeline.wav"), &played);
    write_wav(&media.join("live.wav"), &live);
    engine
        .project
        .execute_all(vec![
            TrackAction::AddTrack {
                track: Track::new(TrackId(3), "Rendered: timeline"),
            }
            .into(),
            ItemAction::AddItem {
                item: AudioItem::new("Media/timeline.wav").item(ItemId(3), TrackId(3), 0.0, seconds),
            }
            .into(),
            TrackAction::AddTrack {
                track: Track::new(TrackId(4), "Rendered: live"),
            }
            .into(),
            ItemAction::AddItem {
                item: AudioItem::new("Media/live.wav").item(ItemId(4), TrackId(4), 0.0, seconds),
            }
            .into(),
        ])
        .expect("the renders");
    let saved = engine.save().expect("saved");
    let peak = |a: &[f32]| a.iter().fold(0.0f32, |p, s| p.max(s.abs()));
    println!(
        "saved {} (timeline peak {:.3}, live peak {:.3})",
        saved.display(),
        peak(&played),
        peak(&live)
    );
}
