//! Compare the master file, the graph stepped one device block at a time
//! and the same graph split between the device and Buffer Guard.
use super::{old_ahead::set_render_ahead, old_pdc::render_service, old_support::Song};
use crate::{BufferGuard, Config, Output};
use automation::{AutomationAction, Envelope, EnvelopeId, Mode, ModeOwner, Target};
use automation_writing::WritingAction;
use curve::Point;
use track::TrackId;

const TRACK: TrackId = TrackId(1);
const ID: EnvelopeId = EnvelopeId(1);
const BLOCK: u32 = 128;

fn point(frame: u32, value: f64) -> Point {
    Point::new(f64::from(frame) / 48_000.0, value)
}

fn song(name: &str, ahead: bool, live: bool, points: Vec<Point>) -> Song {
    configured(name, ahead, live, points, Output::Offline)
}

fn configured(name: &str, ahead: bool, live: bool, points: Vec<Point>, output: Output) -> Song {
    let song = Song::configured(
        name,
        None,
        Config {
            output,
            block_frames: BLOCK,
            buffer_guard: Some(BufferGuard {
                block: 512,
                window_ms: 200,
            }),
            ..Config::default()
        },
    );
    song.track(1, "Track", None);
    song.audio(1, 1, 0., &vec![0.5; 192_000]);
    song.act(AutomationAction::AddEnvelope {
        envelope: Envelope {
            points,
            armed: true,
            ..Envelope::new(ID, Target::Volume(TRACK))
        },
    });
    song.act(AutomationAction::SetTrackMode {
        owner: ModeOwner::Track(TRACK),
        mode: Mode::Touch,
    });
    if live {
        song.act(render_ahead::LiveTrackAction::SetTrackRenderLive { track: TRACK, live: true });
    }
    set_render_ahead(&song, ahead);
    song
}

fn blocks(song: &Song, count: usize) -> Vec<f32> {
    (0..count).flat_map(|_| song.render_left(u64::from(BLOCK))).collect()
}

fn same(expected: &[f32], heard: &[f32]) {
    assert_eq!(expected.len(), heard.len());
    for (frame, (a, b)) in expected.iter().zip(heard).enumerate() {
        assert!((a - b).abs() < 1e-6, "frame {frame}: {a} vs {b}");
    }
}

#[test]
fn offline_live_and_ahead_null() {
    let ramp = vec![point(0, 0.), point(2048, 0.), point(12000, 1.), point(16000, 0.25)];
    let whole = song("whole-ramp", false, false, ramp.clone());
    let file = render_service(&whole, render::Source::Master).remove(0);
    assert!(file[12000] > 0.49 && file[16000] < 0.13);
    for (name, ahead, live) in [("whole", false, false), ("live", true, true), ("ahead", true, false)] {
        let song = song(&format!("{name}-null"), ahead, live, ramp.clone());
        song.play_from(0.);
        let heard = blocks(&song, 160);
        same(&file[..heard.len()], &heard);
        if ahead && !live {
            let health = song.engine().audio_health().unwrap();
            assert!(health.ahead_restarts > 0);
            assert_eq!(health.ahead_underruns, 0);
        }
    }
}

#[test]
fn a_point_edit_first_changes_the_same_sample_ahead_and_live() {
    let play = |name: &str, ahead: bool, edit: bool| {
        let song = song(name, ahead, false, vec![point(0, 1.), point(12000, 1.), point(16000, 1.)]);
        song.play_from(0.);
        let mut out = blocks(&song, 64);
        if edit {
            song.act(AutomationAction::SetPoint {
                id: ID,
                index: 2,
                point: point(16000, 0.25),
            });
        }
        out.extend(blocks(&song, 96));
        if ahead {
            assert!(song.engine().audio_health().unwrap().ahead_rewinds > 0);
        }
        out
    };
    let before = play("no-edit", false, false);
    let live = play("edit-live", false, true);
    let ahead = play("edit-ahead", true, true);
    let first = |samples: &[f32]| {
        before
            .iter()
            .zip(samples)
            .position(|(a, b)| (a - b).abs() > 1e-6)
            .expect("audible edit")
    };
    assert_eq!(first(&live), first(&ahead));
    assert_eq!(first(&live), 12001);
    same(&live, &ahead);
}

#[test]
fn a_touch_ahead_is_heard_within_25_ms_and_one_block() {
    let song = song("held-ahead", true, false, vec![point(0, 1.)]);
    song.play_from(0.);
    let before = blocks(&song, 80);
    assert_eq!(before.last(), Some(&0.5));
    let write = |action| {
        song.engine()
            .run(actions::Request {
                by: session::Author::LOCAL,
                action: actions::Action::AutomationWriting(action),
            })
            .expect("writing")
    };
    let touch = serde_json::from_value(
        write(WritingAction::BeginTouch {
            address: Target::Volume(TRACK).into(),
            at: None,
        })
        .unwrap(),
    )
    .unwrap();
    write(WritingAction::TouchValue {
        touch,
        value: 0.25,
        at: None,
    });
    let held = blocks(&song, 96);
    let first = held.iter().position(|&v| v < 0.499).expect("heard the touch");
    eprintln!("touch first heard after {first} frames");
    assert!(first <= 1200 + BLOCK as usize, "touch took {first} frames");
    assert!((held.last().unwrap() - 0.125).abs() < 1e-6);
    write(WritingAction::EndTouch { touch, at: None });
}

#[test]
fn a_three_second_ride_does_not_rebuild_on_every_move() {
    ride(Output::Offline);
}

#[test]
#[ignore = "real-time null device, run in a quiet release slot"]
fn a_ride_on_the_null_device() {
    ride(Output::Null);
}

fn ride(output: Output) {
    use std::sync::atomic::Ordering;
    use transport::Transport as _;
    let real = matches!(output, Output::Null);
    let song = configured(
        if real { "device-ride" } else { "long-ride" },
        true,
        false,
        vec![point(0, 1.)],
        output,
    );
    let bed = vec![0.0001; 192_000];
    for id in 2..=100 {
        song.track(id, "Bed", None);
        song.audio(id, id, 0., &bed);
    }
    song.play_from(0.);
    let engine = song.engine();
    let advance = |count: usize| {
        if real {
            let until = engine.transport.now() + count as u64 * u64::from(BLOCK);
            let start = std::time::Instant::now();
            while engine.transport.now() < until {
                assert!(start.elapsed().as_secs() < 5, "device stopped");
                std::thread::yield_now();
            }
        } else {
            let audio = blocks(&song, count);
            assert!(audio.iter().all(|s| s.is_finite() && *s > 0.10), "gap during ride");
        }
    };
    if real {
        advance(80);
    } else {
        blocks(&song, 80);
    }
    let initial = engine.audio_health().unwrap();
    let guard = engine.mix.lock().unwrap().guard.clone().unwrap();
    let write = |action| {
        engine
            .run(actions::Request {
                by: session::Author::LOCAL,
                action: actions::Action::AutomationWriting(action),
            })
            .expect("writing")
    };
    let touch = serde_json::from_value(
        write(WritingAction::BeginTouch {
            address: Target::Volume(TRACK).into(),
            at: None,
        })
        .unwrap(),
    )
    .unwrap();
    let mut print = guard.print.load(Ordering::Acquire);
    let mut changes = 0;
    for i in 0..375 {
        let value = 0.25 + f64::from(i % 100) / 200.;
        write(WritingAction::TouchValue { touch, value, at: None });
        let next = guard.print.load(Ordering::Acquire);
        changes += usize::from(next != print);
        print = next;
        advance(3);
    }
    let health = engine.audio_health().unwrap();
    eprintln!(
        "{changes} print changes, {} rewinds, {} underruns",
        health.ahead_rewinds, health.ahead_underruns
    );
    assert!((1..188).contains(&changes));
    assert_eq!(health.ahead_underruns, initial.ahead_underruns);
    if real {
        eprintln!(
            "additional xruns {}, gaps {} ms, over budget {}",
            health.xruns - initial.xruns,
            health.gap_ms - initial.gap_ms,
            health.over_budget - initial.over_budget
        );
        assert_eq!(health.xruns, initial.xruns);
        assert_eq!(health.gap_ms, initial.gap_ms);
    }
    write(WritingAction::EndTouch { touch, at: None });
}

#[test]
fn switching_the_monitor_to_direct_keeps_the_ramp_on_its_frames() {
    use mixer::{Input, MixerAction, Monitoring};
    let song = Song::configured(
        "monitor-ramp",
        None,
        Config {
            output: Output::Offline,
            block_frames: BLOCK,
            loopback: Some(audio_device::Latency {
                input_frames: 128,
                output_frames: 128,
            }),
            ..Config::default()
        },
    );
    song.track(1, "Input", None);
    song.act(MixerAction::SetInput {
        id: TRACK,
        input: Some(Input::Audio { channel: 0 }),
        port: None,
    });
    song.act(MixerAction::SetMonitoring {
        id: TRACK,
        monitoring: Monitoring::On,
    });
    song.act(MixerAction::SetRecordArm { id: TRACK, armed: true });
    song.act(AutomationAction::AddEnvelope {
        envelope: Envelope {
            points: vec![point(0, 0.25), point(8192, 1.)],
            ..Envelope::new(ID, Target::Volume(TRACK))
        },
    });
    song.act(AutomationAction::SetTrackMode {
        owner: ModeOwner::Track(TRACK),
        mode: Mode::Read,
    });
    let engine = song.engine();
    engine.play_at_inputs(vec![vec![0.5; 128]]).unwrap();
    let play = |mode| {
        song.transport(transport::TransportAction::Stop);
        assert!(engine.set_low_latency(mode));
        assert_eq!(engine.monitor_route(TRACK).direct, mode == crate::LowLatency::Always);
        song.play_from(0.);
        blocks(&song, 80)
    };
    let normal = play(crate::LowLatency::Off);
    let direct = play(crate::LowLatency::Always);
    assert!(direct[2048] < 0.24 && direct[8192] > 0.49, "{} {}", direct[2048], direct[8192]);
    same(&normal[1024..], &direct[1024..]);
}

#[test]
fn a_ramp_after_4096_frames_of_latency_nulls() {
    let host = super::old_support::InProcess::new(vec![super::old_pdc::late_by("late", 4096)]);
    let play = |delayed| {
        let song = Song::playing(if delayed { "late-ramp" } else { "dry-ramp" }, BLOCK, Some(&host));
        song.track(1, "Track", None);
        song.audio(1, 1, 0., &vec![0.5; 48_000]);
        if delayed {
            song.effect(effect_chains::Owner::Track(TRACK), 10, "clap:late", &[]);
        }
        song.act(AutomationAction::AddEnvelope {
            envelope: Envelope {
                points: vec![point(0, 0.25), point(16000, 1.)],
                ..Envelope::new(ID, Target::Volume(TRACK))
            },
        });
        song.play_from(0.);
        blocks(&song, 160)
    };
    let dry = play(false);
    let late = play(true);
    assert!(dry[0] < 0.13 && dry[16000] > 0.49);
    assert!(late[..4096].iter().all(|&v| v == 0.));
    same(&dry[..dry.len() - 4096], &late[4096..]);
}

#[test]
fn the_loop_and_locate_use_the_same_frames_ahead() {
    use transport::TransportAction;
    let play = |ahead| {
        let song = song(
            if ahead { "ahead-jump" } else { "live-jump" },
            ahead,
            false,
            vec![point(0, 0.25), point(12000, 1.)],
        );
        song.transport(TransportAction::SetLoopRange { start: 0.0625, end: 0.25 });
        song.transport(TransportAction::SetLooping { on: true });
        song.play_from(0.);
        let mut out = blocks(&song, 120);
        song.transport(TransportAction::Seek { seconds: 0.1875 });
        out.extend(blocks(&song, 80));
        out
    };
    let whole = play(false);
    assert!(whole[11999] > 0.49 && whole[12000] < 0.23);
    same(&whole, &play(true));
}

#[test]
fn only_a_parameter_on_an_ahead_chain_invalidates_the_window() {
    use project::Project;
    use std::sync::atomic::Ordering;
    for live in [false, true] {
        let song = song(if live { "live-fx" } else { "ahead-fx" }, true, live, vec![point(0, 1.)]);
        song.effect(effect_chains::Owner::Track(TRACK), 10, "fts:eq", &[]);
        song.play_from(0.);
        blocks(&song, 80);
        let engine = song.engine();
        let project = engine.project.state();
        let mut mix = engine.mix.lock().unwrap();
        let guard = mix.guard.clone().unwrap();
        let print = || guard.print.load(Ordering::Acquire);
        let mut hold = |value| mix.hold_parameter(&engine.writing, &project, 10, &parameters::ParameterId::Number(0), value);
        let before = print();
        hold(Some(Some(0.5)));
        let during = print();
        assert_eq!(before != during, !live);
        hold(Some(Some(0.5)));
        assert_eq!(print(), during);
        hold(None);
        assert_eq!(print() != during, !live);
    }
}
