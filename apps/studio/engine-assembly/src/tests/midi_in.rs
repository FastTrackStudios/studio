//! MIDI in reaches an instrument: a note played on a keyboard plugged into
//! a computer made here (`midi_ports::fake`) sounds from a synth track whose
//! input is its port, in an offline engine stepped block by block, from the
//! frame the stamping rule gives, as the synth plays that note handed it
//! there by hand. Monitoring decides whether it's heard.
//!
//! The ports are stamped by a clock the test sets, so where the note lands
//! is worked out, not timed.

use super::studio_parts;
use std::sync::Arc;

use crate::{Config, Engine, Output};
use audio::Audio;
use midi::{Midi, MidiEvent};
use midi_device::{Direction, MidiDevice, MidiDeviceAction};
use midi_ports::{
    Clock, MidiPorts,
    fake::{Computer, Source},
};
use mixer::{Input, MixerAction, Monitoring};
use processor::{Format, Processor, Rig};
use project::{Project, ProjectAction};
use time::{Block, SampleRate};
use track::{Track, TrackAction, TrackId};

const BLOCK: u32 = 512;
const RATE: SampleRate = SampleRate::constant(48_000);

/// An offline engine with a synth track (track 1, the synth its first
/// slot), its input a keyboard, monitored as `monitoring` says;
/// the keyboard to play.
pub(super) fn keys(monitoring: Monitoring, clock: &Clock) -> (Engine, Arc<MidiPorts>, Source) {
    keys_guarded(monitoring, clock, None)
}

/// Armed, as a track played from a keyboard is: monitoring is an armed
/// track's only (the owner, 2026-12-02).
const ARMED: bool = true;

/// [`keys`]; with `guard` (`Some(on)`), Buffer Guard there (blocks of
/// 2,048 ahead), on or off, and a second synth track (track 2) playing a
/// part from the timeline: rendered ahead, the keyboard's track live.
fn keys_guarded(monitoring: Monitoring, clock: &Clock, guard: Option<bool>) -> (Engine, Arc<MidiPorts>, Source) {
    keys_armed(monitoring, ARMED, clock, guard)
}

/// [`keys_guarded`], the keys' track record-armed when `armed`.
fn keys_armed(monitoring: Monitoring, armed: bool, clock: &Clock, guard: Option<bool>) -> (Engine, Arc<MidiPorts>, Source) {
    let guarded = guard.is_some();
    let engine = studio_parts::start(Config {
        output: Output::Offline,
        block_frames: BLOCK,
        buffer_guard: guarded.then_some(crate::BufferGuard {
            block: 2_048,
            window_ms: 200,
        }),
        ..Config::default()
    })
    .unwrap();
    if let Some(on) = guard {
        let body: action_call::Value =
            serde_json::from_value(serde_json::json!({"action": "render_ahead.set_render_ahead", "on": on})).unwrap();
        engine
            .run(actions::Request {
                by: session::Author::LOCAL,
                action: actions::Action::from_value(body).unwrap(),
            })
            .unwrap();
        let mut part = midi_item::MidiItem::new();
        for n in 0..8i64 {
            part.notes.insert(
                midi_item::NoteId(n as u64),
                midi_item::Note::new(
                    n * midi_item::TICKS_PER_QUARTER / 2,
                    midi_item::TICKS_PER_QUARTER / 2,
                    48 + n as u8,
                    90,
                ),
            );
        }
        engine
            .project
            .execute_all(vec![
                TrackAction::AddTrack {
                    track: Track::new(TrackId(2), "Pad"),
                }
                .into(),
                item::ItemAction::AddItem {
                    item: part.item(item::ItemId(2), TrackId(2), 0.0, 4.0),
                }
                .into(),
                add_block(effect_chains::Owner::Track(TrackId(2)), effect_block(20, "fts:synth", "fts:synth")),
            ])
            .unwrap();
    }
    let computer = Computer::new();
    let keyboard = computer.source("studio test keyboard", "Keys");
    let ports = Arc::new(computer.ports("studio engine tests", clock.clone()).unwrap());
    let listed = ports.state();
    let inputs: Vec<_> = listed.devices(Direction::Input).collect();
    let device = inputs.iter().position(|port| port.name == "Keys").expect("the keyboard is listed");
    ports
        .execute(MidiDeviceAction::EnableInput {
            port: inputs[device].id.clone(),
            enabled: true,
        })
        .unwrap();
    engine.open_midi(ports.clone());
    engine
        .project
        .execute_all(vec![
            TrackAction::AddTrack {
                track: Track::new(TrackId(1), "Keys"),
            }
            .into(),
            add_block(effect_chains::Owner::Track(TrackId(1)), effect_block(10, "fts:synth", "fts:synth")),
            ProjectAction::Mixer(MixerAction::SetInput {
                id: TrackId(1),
                input: Some(Input::Midi {
                    device: Some(u8::try_from(device).unwrap()),
                    channel: None,
                }),
                port: None,
            }),
            ProjectAction::Mixer(MixerAction::SetMonitoring {
                id: TrackId(1),
                monitoring,
            }),
            ProjectAction::Mixer(MixerAction::SetRecordArm { id: TrackId(1), armed }),
        ])
        .unwrap();
    (engine, ports, keyboard)
}

/// One block rendered; its left channel.
pub(super) fn block(engine: &Engine) -> Vec<f32> {
    let mut samples = Vec::new();
    engine.render_into(u64::from(BLOCK), &mut samples).unwrap();
    samples.into_iter().step_by(2).collect()
}

/// The synth handed `note` at `offset` of its first block, by hand.
fn by_hand(note: MidiEvent, blocks: u32) -> Vec<f32> {
    let (controller, processor) = synth_engine::Synth::new(BLOCK, RATE.hz() as f32);
    controller.play(Box::new(synth_dsp::NativeOscillator::new(RATE.hz()))).unwrap();
    let mut synth: Box<dyn Processor> = Box::new(processor);
    let format = Format {
        max_frames: BLOCK,
        channels: 2,
        events: 64,
    };
    let mut rig = Rig::new(&*synth, &format);
    let mut block = Block::new(0, BLOCK, RATE);
    let mut out = Vec::new();
    for n in 0..blocks {
        rig.clear_inputs(BLOCK);
        if n == 0 {
            assert!(rig.input::<Midi>(0).unwrap().push(note));
        }
        rig.run(&mut *synth, &block);
        out.extend_from_slice(rig.output::<Audio>(0).unwrap().channel(0));
        block = block.next();
    }
    out
}

/// [`play_c`] with the pad sounding before the note: the blocks from
/// 11 ms on, the left channel.
fn play_c_with_song(engine: &Engine, ports: &MidiPorts, keyboard: &mut Source, clock: &Clock, blocks: u32) -> Vec<f32> {
    play_maybe_c(engine, ports, keyboard, clock, blocks, true)
}

/// [`play_c_with_song`], the note played only when `note`.
fn play_maybe_c(engine: &Engine, ports: &MidiPorts, keyboard: &mut Source, clock: &Clock, blocks: u32, note: bool) -> Vec<f32> {
    use transport::Transport as _;
    engine
        .transport
        .execute(transport::TransportAction::SetMetronome { on: false })
        .unwrap();
    engine.transport.execute(transport::TransportAction::Play).unwrap();
    // A few blocks in, the pad rendered ahead.
    for _ in 0..8 {
        let _ = block(engine);
    }
    clock.set(1_000);
    let _ = block(engine);
    clock.set(3_500);
    if note {
        keyboard.send(&[0x90, 60, 100]);
        assert_eq!(ports.arrived(), 1);
    }
    clock.set(11_000);
    (0..blocks).flat_map(|_| block(engine)).collect()
}

/// Play middle C on the keyboard at `at_us` on the test's clock, after a
/// block rendered at 1 ms; render the blocks from 11 ms on.
fn play_c(engine: &Engine, ports: &MidiPorts, keyboard: &mut Source, clock: &Clock, blocks: u32) -> Vec<f32> {
    clock.set(1_000);
    let before = block(engine);
    assert!(before.iter().all(|sample| *sample == 0.0), "silent before the note");
    clock.set(3_500);
    keyboard.send(&[0x90, 60, 100]);
    assert_eq!(ports.arrived(), 1);
    clock.set(11_000);
    (0..blocks).flat_map(|_| block(engine)).collect()
}

/// Block `id` running `effect` (`fts:synth`, `clap:…`), called `name`.
pub(super) fn effect_block(id: u64, effect: &str, name: &str) -> signal::Block {
    let processor = plugin_host::PluginId::parse(effect).expect("format:id");
    let mut block = signal::Block::new(id.to_string(), signal::BlockKind::from_processor(&processor, String::new()));
    block.name = name.into();
    block
}

/// `block` added at the end of `owner`'s chain.
pub(super) fn add_block(owner: effect_chains::Owner, block: signal::Block) -> ProjectAction {
    let action = signal::ChainAction::AddBlock {
        layer: signal::MAIN.into(),
        block,
        at: None,
    };
    ProjectAction::Effects(effect_chains::EffectsAction { owner, action })
}

#[test]
fn a_note_played_on_a_port_sounds_from_the_track_s_synth_on_its_frame() {
    let clock = Clock::manual(0);
    let (engine, ports, mut keyboard) = keys(Monitoring::On, &clock);
    let heard = play_c(&engine, &ports, &mut keyboard, &clock, 4);
    // Arrived 2.5 ms into the window that opened at 1 ms: 120 frames into
    // the next block.
    let expected = by_hand(MidiEvent::note_on(120, 0, 60, 100), 4);
    let onset = heard.iter().position(|sample| *sample != 0.0).expect("it sounds");
    assert!((120..124).contains(&onset), "from frame 120 of its block ({onset})");
    assert_eq!(heard, expected, "frame for frame the synth handed the note there");
}

#[test]
fn a_track_not_monitored_doesn_t_hear_its_input() {
    let clock = Clock::manual(0);
    let (engine, ports, mut keyboard) = keys_armed(Monitoring::Auto, false, &clock, None);
    // Auto and not armed: not heard.
    let heard = play_c(&engine, &ports, &mut keyboard, &clock, 2);
    assert!(heard.iter().all(|sample| *sample == 0.0), "auto monitoring, not armed");
}

/// The case Signal lives on: an instrument played from a keyboard while
/// the rest of the song plays rendered ahead (Buffer Guard on, a second
/// synth playing its part from the timeline in blocks of 2,048). A track
/// whose input is heard is live, so the note sounds on the very frame it
/// does with Buffer Guard off: 120 frames into the block after it arrived,
/// the block's latency and nothing more, frame for frame the same song.
#[test]
fn a_note_played_while_the_rest_plays_ahead_sounds_on_its_frame() {
    let heard = |guarded: bool| {
        let clock = Clock::manual(0);
        let (engine, ports, mut keyboard) = keys_guarded(Monitoring::On, &clock, Some(guarded));
        let before = play_c_with_song(&engine, &ports, &mut keyboard, &clock, 6);
        let health = engine.audio_health().unwrap_or_default();
        (before, health)
    };
    let (off, off_health) = heard(false);
    assert_eq!(off_health.ahead_restarts, 0, "off: nothing ahead");
    let (on, health) = heard(true);
    assert_eq!(health.ahead_restarts, 1, "the pad was rendered ahead");
    assert_eq!(health.ahead_underruns, 0);
    let worst = off.iter().zip(&on).map(|(a, b)| (a - b).abs()).fold(0.0_f32, f32::max);
    let first = off.iter().zip(&on).position(|(a, b)| (a - b).abs() >= 1e-5);
    assert!(
        worst < 1e-5,
        "Buffer Guard parts from the song by {worst}, from frame {first:?} (blocks of {BLOCK}); {health:?}"
    );
    assert!(on.iter().any(|s| *s != 0.0), "it sounds");
}

/// Note to sound, in samples, while another track plays (rendered ahead
/// with Buffer Guard on): the keys' track armed and monitoring, armed on
/// auto (playing, not recording), monitoring but not armed, or neither. Each with Buffer Guard on and
/// off, rendered with the note and without it; the sound starts where the
/// two first part. The note arrives 120 frames into a block's window
/// (2.5 ms after it opened, the test's clock), so a sound `onset` frames
/// into the block after is `onset + BLOCK - 120` samples after it.
#[test]
fn note_to_sound_is_the_device_block_with_or_without_buffer_guard() {
    let latency = |monitoring: Monitoring, armed: bool, guard: bool| -> Option<usize> {
        let render = |note: bool| {
            let clock = Clock::manual(0);
            let (engine, ports, mut keyboard) = keys_armed(monitoring, armed, &clock, Some(guard));
            play_maybe_c(&engine, &ports, &mut keyboard, &clock, 4, note)
        };
        let (with, without) = (render(true), render(false));
        with.iter()
            .zip(&without)
            .position(|(a, b)| (a - b).abs() > 1e-6)
            .map(|onset| onset + BLOCK as usize - 120)
    };
    for (monitoring, armed, expected, case) in [
        // The block, and one frame: the synth's attack starts from 0.
        (Monitoring::On, true, Some(BLOCK as usize + 1), "armed, monitoring on"),
        (
            Monitoring::Auto,
            true,
            None,
            "armed, monitoring on auto, playing, not recording (tape style: heard only while stopped)",
        ),
        (
            Monitoring::On,
            false,
            None,
            "monitoring on, not armed: monitoring is an armed track's only",
        ),
        (
            Monitoring::Off,
            false,
            None,
            "neither armed nor monitored: its input is heard nowhere",
        ),
    ] {
        let (off, on) = (latency(monitoring, armed, false), latency(monitoring, armed, true));
        assert_eq!(off, expected, "{case}, Buffer Guard off: note to sound");
        assert_eq!(on, off, "{case}: Buffer Guard on hears the note as off does");
    }
}

/// The track disarmed, its input chosen anew or unheard, with a key held:
/// the key coming up reaches nobody, so the note ends there.
#[test]
fn a_key_held_as_its_track_is_disarmed_does_not_ring_on() {
    let off = [
        MixerAction::SetRecordArm {
            id: TrackId(1),
            armed: false,
        },
        MixerAction::SetMonitoring {
            id: TrackId(1),
            monitoring: Monitoring::Off,
        },
        MixerAction::SetInput {
            id: TrackId(1),
            input: Some(Input::Audio { channel: 0 }),
            port: None,
        },
    ];
    for off in off {
        let clock = Clock::manual(0);
        let (engine, ports, mut keyboard) = keys(Monitoring::On, &clock);
        let heard = play_c(&engine, &ports, &mut keyboard, &clock, 20);
        assert!(heard.iter().any(|sample| sample.abs() > 0.01), "it sounds");
        engine.project.execute(ProjectAction::Mixer(off.clone())).unwrap();
        for _ in 0..400 {
            let _ = block(&engine);
        }
        let after = block(&engine).iter().fold(0.0_f32, |most, sample| most.max(sample.abs()));
        assert!(after < 1e-3, "{off:?}: {after}");
    }
}

#[test]
fn the_first_note_after_two_seconds_stopped_keeps_its_sample_offset() {
    let clock = Clock::manual(0);
    let (engine, ports, mut keyboard) = keys(Monitoring::On, &clock);
    engine.render_into(96_000, &mut Vec::new()).unwrap();
    let heard = play_c(&engine, &ports, &mut keyboard, &clock, 4);
    assert_eq!(heard, by_hand(MidiEvent::note_on(120, 0, 60, 100), 4));
}
