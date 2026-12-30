//! A monitored input is heard through its track: its fader (and chain and
//! routing) apply, as REAPER's and old Studio's input monitoring did. With
//! no sound card, the offline device's inputs hear its own output 600
//! frames late (a cable from the outputs back to the inputs), so a
//! monitored track at half volume makes every frame the dry mix plus half
//! of what was played 600 frames before. Off, or on auto while playing (not
//! recording), it's the dry mix alone.

use super::studio_parts;
use crate::{Config, Engine, Output};
use audio_device::Latency;
use item::{ItemAction, ItemId};
use midi_conventions::{Role as MidiRole, TRIGGER_LENGTH, click};
use midi_item::{MidiItem, Note, NoteId, TICKS_PER_QUARTER as Q};
use mixer::{Input, MixerAction, Monitoring, StripId};
use project::{Project, ProjectAction};
use track::{Track, TrackAction, TrackId};
use transport::{Transport, TransportAction};

const BLOCK: u32 = 512;
const ROUND_TRIP: Latency = Latency {
    input_frames: 200,
    output_frames: 400,
};
const DELAY: usize = 600;
const FRAMES: u64 = 48_000;

/// The click on track 1; track 2 "Mic" armed on input 0 at half volume,
/// monitored as `monitoring` (none: no Mic track at all). The left side
/// of the first second, played from the start.
fn played(monitoring: Option<Monitoring>) -> Vec<f32> {
    play_route(monitoring, crate::LowLatency::Off, BLOCK)
}

fn play_route(monitoring: Option<Monitoring>, mode: crate::LowLatency, frames: u32) -> Vec<f32> {
    let engine: Engine = studio_parts::start(Config {
        output: Output::Offline,
        block_frames: frames,
        loopback: Some(ROUND_TRIP),
        ..Config::default()
    })
    .expect("the offline output always opens");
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
    if let Some(monitoring) = monitoring {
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
                monitoring,
            }),
            ProjectAction::Mixer(MixerAction::SetVolume {
                id: StripId::Track(TrackId(2)),
                gain: 0.5,
            }),
        ]);
    }
    assert!(engine.set_low_latency(mode));
    engine.project.execute_all(actions).unwrap();
    if monitoring == Some(Monitoring::On) {
        let warning = engine.monitor_warning(TrackId(2)).unwrap();
        assert!(warning.contains("12.50 ms exceeds 10 ms"), "{warning}");
    }
    let route = engine.monitor_route(TrackId(2));
    assert_eq!(
        route.direct,
        monitoring == Some(Monitoring::On) && mode == crate::LowLatency::Always,
        "{route:?}"
    );
    engine.transport.execute(TransportAction::Play).unwrap();
    let wav = engine.render_wav(FRAMES).unwrap();
    let mut reader = hound::WavReader::new(std::io::Cursor::new(wav)).expect("a WAV file");
    reader.samples::<f32>().step_by(2).map(|sample| sample.expect("a sample")).collect()
}

#[test]
fn a_monitored_input_is_heard_through_its_tracks_fader() {
    let dry = played(None);
    assert!(dry.iter().any(|sample| *sample != 0.0), "the click plays");
    let heard = played(Some(Monitoring::On));
    for n in 0..heard.len() {
        let back = if n >= DELAY { 0.5 * heard[n - DELAY] } else { 0.0 };
        assert_eq!(
            heard[n],
            dry[n] + back,
            "frame {n}: the dry mix and half of what played {DELAY} frames before"
        );
    }
    assert_ne!(heard, dry, "the input was heard");
}

#[test]
fn off_or_on_auto_while_playing_the_input_isnt_heard() {
    let dry = played(None);
    assert_eq!(played(Some(Monitoring::Off)), dry);
    assert_eq!(played(Some(Monitoring::Auto)), dry, "auto, playing, not recording: tape style");
}

// ── monitoring is an armed track's only (the owner, 2026-12-02) ─────────

/// An engine with a synth on track 1 and "Mic" (track 2) on input 0 at
/// half volume, monitoring on, armed as `armed`; Buffer Guard there (on
/// when `guard`).
fn mic(armed: bool, guard: bool) -> Engine {
    let engine: Engine = studio_parts::start(Config {
        output: Output::Offline,
        block_frames: BLOCK,
        loopback: Some(ROUND_TRIP),
        buffer_guard: Some(crate::BufferGuard {
            block: 1_024,
            window_ms: 200,
        }),
        ..Config::default()
    })
    .expect("the offline output always opens");
    if guard {
        let body: action_call::Value =
            serde_json::from_value(serde_json::json!({"action": "render_ahead.set_render_ahead", "on": true})).unwrap();
        engine
            .run(actions::Request {
                by: session::Author::LOCAL,
                action: actions::Action::from_value(body).unwrap(),
            })
            .unwrap();
    }
    engine.transport.execute(TransportAction::SetMetronome { on: false }).unwrap();
    // A synth holding one note the whole time: the input is never silent,
    // so where it is heard shows on every frame.
    let mut content = MidiItem::new();
    content.notes.insert(NoteId(1), Note::new(0, 16 * Q, 57, 100));
    let item = content.item(ItemId(1), TrackId(1), 0.0, 4.0);
    let synth = plugin_host::PluginId::parse("fts:synth").unwrap();
    let block = signal::Block::new("10".to_string(), signal::BlockKind::from_processor(&synth, String::new()));
    engine
        .project
        .execute_all(vec![
            TrackAction::AddTrack {
                track: Track::new(TrackId(1), "Synth"),
            }
            .into(),
            ItemAction::AddItem { item }.into(),
            ProjectAction::Effects(effect_chains::EffectsAction {
                owner: effect_chains::Owner::Track(TrackId(1)),
                action: signal::ChainAction::AddBlock {
                    layer: signal::MAIN.into(),
                    block,
                    at: None,
                },
            }),
            TrackAction::AddTrack {
                track: Track::new(TrackId(2), "Mic"),
            }
            .into(),
            ProjectAction::Mixer(MixerAction::SetInput {
                id: TrackId(2),
                input: Some(Input::Audio { channel: 0 }),
                port: None,
            }),
            ProjectAction::Mixer(MixerAction::SetMonitoring {
                id: TrackId(2),
                monitoring: Monitoring::On,
            }),
            ProjectAction::Mixer(MixerAction::SetRecordArm { id: TrackId(2), armed }),
            ProjectAction::Mixer(MixerAction::SetVolume {
                id: StripId::Track(TrackId(2)),
                gain: 0.5,
            }),
        ])
        .unwrap();
    engine.transport.execute(TransportAction::Play).unwrap();
    engine
}

/// `blocks` blocks, `arm(block)` before each (Some: set the arm); the left
/// channel.
fn blocks(engine: &Engine, blocks: usize, arm: impl Fn(usize) -> Option<bool>) -> Vec<f32> {
    let mut out = Vec::new();
    for b in 0..blocks {
        if let Some(armed) = arm(b) {
            engine
                .project
                .execute(ProjectAction::Mixer(MixerAction::SetRecordArm { id: TrackId(2), armed }))
                .unwrap();
        }
        let wav = engine.render_wav(u64::from(BLOCK)).unwrap();
        let mut reader = hound::WavReader::new(std::io::Cursor::new(wav)).expect("a WAV file");
        out.extend(reader.samples::<f32>().step_by(2).map(|sample| sample.expect("a sample")));
    }
    out
}

/// Monitoring on, not armed: the input is heard nowhere, and the track is
/// not live (it can be rendered ahead), Buffer Guard on or off.
#[test]
fn monitoring_on_unarmed_hears_nothing_and_is_not_live() {
    for guard in [false, true] {
        let unarmed = mic(false, guard);
        assert!(!unarmed.live_tracks().contains(&TrackId(2)), "not armed: not live");
        let heard = blocks(&unarmed, 80, |_| None);
        let dry = blocks(&mic(false, false), 80, |_| None);
        // Unarmed: what the click alone plays (the input, the click 600
        // frames later, would be in it if heard).
        let alone = {
            let engine = mic(false, false);
            engine
                .project
                .execute(ProjectAction::Mixer(MixerAction::SetVolume {
                    id: StripId::Track(TrackId(2)),
                    gain: 0.0,
                }))
                .unwrap();
            blocks(&engine, 80, |_| None)
        };
        assert_eq!(dry, alone, "Buffer Guard off: the mic adds nothing");
        let worst = heard.iter().zip(&alone).map(|(a, b)| (a - b).abs()).fold(0.0_f32, f32::max);
        assert!(worst < 1e-5, "Buffer Guard {guard}: unarmed, the input is heard ({worst})");
    }
}

/// The first frame from which `out` is the dry mix plus half of what it
/// played [`DELAY`] frames before, to its end: where the input came in.
fn input_from(out: &[f32], dry: &[f32]) -> Option<usize> {
    let holds = |n: usize| {
        let back = if n >= DELAY { 0.5 * out[n - DELAY] } else { 0.0 };
        (out[n] - (dry[n] + back)).abs() <= 1e-6
    };
    let last_miss = (0..out.len()).rev().find(|n| !holds(*n))?;
    Some(last_miss + 1)
}

/// Armed while playing: the input comes in and the track is live. With
/// Buffer Guard off, on the very block it was armed before. With it on,
/// the switch is exact (the frames rendered ahead played to their end
/// first), so it comes in when they run out: within the window (200 ms),
/// measured.
#[test]
fn arming_brings_the_input_in_and_makes_the_track_live() {
    const ARM: usize = 40;
    let alone = {
        let engine = mic(false, false);
        engine
            .project
            .execute(ProjectAction::Mixer(MixerAction::SetVolume {
                id: StripId::Track(TrackId(2)),
                gain: 0.0,
            }))
            .unwrap();
        blocks(&engine, 120, |_| None)
    };
    let from = ARM * BLOCK as usize;
    let off = mic(false, false);
    let heard_off = blocks(&off, 120, |b| (b == ARM).then_some(true));
    assert!(off.live_tracks().contains(&TrackId(2)), "armed: live");
    assert_eq!(
        input_from(&heard_off, &alone),
        Some(from),
        "Buffer Guard off: in from the block it was armed before"
    );
    let on = mic(false, true);
    let heard_on = blocks(&on, 120, |b| (b == ARM).then_some(true));
    let came = input_from(&heard_on, &alone).expect("in, Buffer Guard on");
    let late_ms = came.saturating_sub(from) as f64 * 1_000.0 / 48_000.0;
    assert!(
        came >= from && late_ms <= 200.0 + 1_000.0 * f64::from(BLOCK) / 48_000.0,
        "within the window: {late_ms:.1} ms"
    );
    assert!(on.live_tracks().contains(&TrackId(2)));
}

/// Disarmed while playing, Buffer Guard on: the track goes back ahead, and
/// what is heard is what Buffer Guard off plays (disarming's own cut of
/// the input and nothing more: no click of the switch's).
#[test]
fn disarming_returns_the_track_ahead_without_a_click_of_its_own() {
    const DISARM: usize = 40;
    let whole = blocks(&mic(true, false), 140, |b| (b == DISARM).then_some(false));
    let on = mic(true, true);
    let guarded = blocks(&on, 140, |b| (b == DISARM).then_some(false));
    assert!(!on.live_tracks().contains(&TrackId(2)), "disarmed: not live");
    let worst = whole.iter().zip(&guarded).map(|(a, b)| (a - b).abs()).fold(0.0_f32, f32::max);
    let step = |out: &[f32]| out.windows(2).map(|w| (w[0] - w[1]).abs()).fold(0.0_f32, f32::max);
    assert!(
        step(&guarded) <= step(&whole) + 1e-5,
        "no step beyond Buffer Guard off's: {} against {}",
        step(&guarded),
        step(&whole)
    );
    assert!(worst < 1e-5, "Buffer Guard plays what off plays, through the disarm: {worst}");
}

#[test]
fn a_direct_input_is_heard_once_at_its_fader_level() {
    for frames in [32, 64, 128, 256] {
        let dry = play_route(None, crate::LowLatency::Off, frames);
        let start = dry.iter().position(|s| s.abs() > 1e-6).unwrap();
        let ordinary = play_route(Some(Monitoring::On), crate::LowLatency::Off, frames);
        for mode in [crate::LowLatency::Always, crate::LowLatency::Automatic] {
            let direct = play_route(Some(Monitoring::On), mode, frames);
            let returned = direct.iter().zip(&dry).position(|(a, b)| (a - b).abs() > 5e-7).unwrap();
            assert_eq!(returned - start, DELAY, "{mode:?} at {frames}");
            eprintln!("{mode:?} at {frames} frames, loopback {} frames", returned - start);
            assert!(direct.iter().any(|v| *v != 0.));
            assert_eq!(direct.iter().zip(&ordinary).position(|(x, y)| x != y), None, "{mode:?} at {frames}");
        }
    }
}
