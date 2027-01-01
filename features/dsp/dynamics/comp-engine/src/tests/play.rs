//! `process`, called by hand: the compressor on the engine plays exactly
//! what dynamics-dsp's chain plays called directly, parameter and profile
//! changes included; its declared latency is what an impulse measures;
//! nothing is allocated on the audio thread while another thread changes
//! its parameters; and a slot's list of values is the whole truth.

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
};

use crate::{Comp, CompError, Stage, Values};
use audio::Audio;
use comp::id;
use parameters::{Normalized, ParameterId};
use processor::{Format, Processor, Rig};
use time::{Block, SampleRate};

architect::rt::count_allocations!();

const RATE: SampleRate = SampleRate::constant(48_000);
const FRAMES: u32 = 256;
const FORMAT: Format = Format {
    max_frames: FRAMES,
    channels: 2,
    events: 8,
};

/// Hits over a bed, different per side: something to compress.
fn input(n: usize, channel: usize) -> f32 {
    let bed = (((n * 13 + channel * 7) % 97) as f32 / 97.0 - 0.5) * 0.2;
    if n % 2_400 < 40 { 0.9 - channel as f32 * 0.2 } else { bed }
}

fn profile(name: &str) -> f64 {
    let at = comp::profiles::profile_index(name).expect("a profile");
    at as f64 / (comp::profiles::PROFILES.len() - 1) as f64
}

/// Run `blocks` blocks through the engine's compressor, setting `changes`
/// (block, parameter, normalized value) before their block.
fn through_the_engine(blocks: usize, changes: &[(usize, &str, f64)]) -> [Vec<f32>; 2] {
    let (controller, mut comp) = Comp::new(RATE, FRAMES);
    let mut rig = Rig::new(&comp, &FORMAT);
    let mut out = [Vec::new(), Vec::new()];
    let mut block = Block::new(0, FRAMES, RATE);
    for n in 0..blocks {
        for (_, name, value) in changes.iter().filter(|(at, ..)| *at == n) {
            controller
                .set(&ParameterId::name(*name), Normalized::new(*value))
                .expect("a compressor parameter");
        }
        rig.clear_inputs(FRAMES);
        let sound = rig.input::<Audio>(0).expect("a sound in");
        for channel in 0..2 {
            for (k, sample) in sound.channel_mut(channel).iter_mut().enumerate() {
                *sample = input(n * FRAMES as usize + k, channel);
            }
        }
        rig.run(&mut comp, &block);
        let played = rig.output::<Audio>(0).expect("a sound out");
        for (channel, out) in out.iter_mut().enumerate() {
            out.extend_from_slice(played.channel(channel));
        }
        block = block.next();
    }
    out
}

/// The same, through dynamics-dsp's chain called directly: the values
/// written in where anything changes.
fn by_hand(blocks: usize, changes: &[(usize, &str, f64)]) -> [Vec<f32>; 2] {
    let mut values = Values::default();
    let mut stage = Stage::new(&values, RATE, FRAMES);
    let parameters = comp::parameters();
    let mut out = [Vec::new(), Vec::new()];
    for n in 0..blocks {
        let before = values;
        for (_, name, value) in changes.iter().filter(|(at, ..)| *at == n) {
            let at = comp::position(name).expect("a compressor parameter");
            values.0[at] = parameters[at].plain(Normalized::new(*value));
        }
        if values != before {
            stage.sync(&values);
        }
        for k in n * FRAMES as usize..(n + 1) * FRAMES as usize {
            let (mut left, mut right) = (f64::from(input(k, 0)), f64::from(input(k, 1)));
            stage.chain.process_sample(&mut left, &mut right);
            out[0].push(left as f32);
            out[1].push(right as f32);
        }
    }
    out
}

#[test]
fn the_places_it_reads_are_the_contracts() {
    let places = crate::places();
    for (at, name) in &places {
        assert_eq!(comp::position(name), Some(*at), "{name}");
    }
    // Every parameter the engine reads is placed: all but the two macro
    // slots, which the face writes through the profile's mapping.
    assert_eq!(places.len(), comp::PARAMETER_COUNT - 2);
}

#[test]
fn it_plays_what_dynamics_dsp_plays_called_directly_through_parameter_and_profile_changes() {
    let changes = [
        (5, id::THRESHOLD, 0.4),
        (10, id::RATIO, 0.6),
        (15, id::STYLE, 1.0 / 3.0),
        (20, id::ATTACK, 0.1),
        (25, &*comp::band_id(id::SC_GAIN, 2), 0.8),
        (30, id::LOOKAHEAD, 0.4),
        (35, id::PROFILE, profile("la2a")),
        (40, id::LA2A_PEAK_REDUCTION, 0.8),
        (45, id::MIX, 0.6),
        (50, id::PROFILE, profile("ssl_bus")),
        (55, id::SIDECHAIN_HIGH_PASS, 0.5),
        (60, id::DRIVE, 0.5),
        (62, id::CHARACTER, 0.5),
        (65, id::RELEASE_SYNC, 1.0),
    ];
    let engine = through_the_engine(80, &changes);
    let direct = by_hand(80, &changes);
    assert!(engine[0].iter().any(|s| s.abs() > 1e-3), "it played");
    for channel in 0..2 {
        if let Some(k) = engine[channel]
            .iter()
            .zip(&direct[channel])
            .position(|(a, b)| a.to_bits() != b.to_bits())
        {
            panic!(
                "channel {channel}: first difference at frame {k}: {} against {}",
                engine[channel][k], direct[channel][k]
            );
        }
    }
}

#[test]
fn clean_batch_accumulates_the_stage_meter_across_spans_without_allocating() {
    use dynamics_dsp::comp::CleanLane;
    let make = || Stage::new(&Values::default(), RATE, FRAMES);
    let mut grouped = [make(), make()];
    let mut scalar = [make(), make()];
    for pass in 0..6 {
        let mut buffers = [([0.; 256], [0.; 256]); 2];
        for (k, (l, r)) in buffers.iter_mut().enumerate() {
            for i in 0..256 {
                l[i] = f64::from(input(i + pass * 256 + k * 53, 0));
                r[i] = f64::from(input(i + pass * 256 + k * 53, 1));
            }
            scalar[k].heard = Default::default();
            grouped[k].heard = Default::default();
        }
        let mut expected = buffers;
        for at in [0..73, 73..256] {
            for (chain, (l, r)) in scalar.iter_mut().zip(&mut expected) {
                chain.process_block(&mut l[at.clone()], &mut r[at.clone()], None);
            }
            let [a, b] = &mut grouped;
            let [(l, r), (u, v)] = &mut buffers;
            architect::rt::assert_no_alloc(|| {
                let mut lanes = [
                    a.clean_lane(&mut l[at.clone()], &mut r[at.clone()], None).unwrap(),
                    b.clean_lane(&mut u[at.clone()], &mut v[at.clone()], None).unwrap(),
                ];
                assert!(CleanLane::process(&mut lanes));
            });
        }
        assert_eq!(expected, buffers);
        for (a, b) in scalar.iter().zip(&grouped) {
            assert_eq!(a.heard, b.heard);
        }
    }
}

#[test]
fn its_declared_latency_is_what_an_impulse_measures() {
    for lookahead in [0.0, 0.5, 1.0] {
        // Below the threshold: the impulse comes out where the delay puts it.
        let mut values = Values::default();
        let at = comp::position(id::LOOKAHEAD).unwrap();
        values.0[at] = comp::parameters()[at].plain(Normalized::new(lookahead));
        let (_, mut comp) = Comp::with_values(values, RATE, FRAMES);
        let mut rig = Rig::new(&comp, &FORMAT);
        let mut heard = Vec::new();
        let mut block = Block::new(0, FRAMES, RATE);
        // Enough blocks to span up to 20 ms lookahead (960 frames at 48 kHz).
        for n in 0..8 {
            rig.clear_inputs(FRAMES);
            if n == 1 {
                for channel in 0..2 {
                    rig.input::<Audio>(0).unwrap().channel_mut(channel)[100] = 0.01;
                }
            }
            rig.run(&mut comp, &block);
            heard.extend_from_slice(rig.output::<Audio>(0).unwrap().channel(0));
            block = block.next();
        }
        let peak = heard
            .iter()
            .enumerate()
            .fold((0, 0.0_f32), |best, (k, s)| if s.abs() > best.1 { (k, s.abs()) } else { best });
        assert_eq!(
            peak.0 as u32 - (FRAMES + 100),
            comp.latency(),
            "lookahead {lookahead}: the impulse lands at {}",
            peak.0
        );
    }
    // The longest lookahead the engine holds: 20 ms, 960 frames at 48 kHz.
    let mut values = Values::default();
    values.0[comp::position(id::LOOKAHEAD).unwrap()] = 20.0;
    assert_eq!(Comp::with_values(values, RATE, FRAMES).1.latency(), 960);
}

#[test]
fn external_key_port_drives_ducking_and_publishes_live_meters() {
    let mut values = Values::default();
    values.0[comp::position(id::THRESHOLD).unwrap()] = -20.0;
    values.0[comp::position(id::RATIO).unwrap()] = 8.0;
    values.0[comp::position(id::KNEE).unwrap()] = 0.0;
    values.0[comp::position(id::ATTACK).unwrap()] = 0.5;
    values.0[comp::position(id::RELEASE).unwrap()] = 20.0;
    values.0[comp::position(id::DUCKING).unwrap()] = 1.0;

    let (controller, mut comp) = Comp::with_values(values, RATE, FRAMES);
    let meters = controller.meters();
    let mut rig = Rig::new(&comp, &FORMAT);
    let mut block = Block::new(0, FRAMES, RATE);

    // Silent key -> main signal passes untouched.
    for _ in 0..8 {
        rig.clear_inputs(FRAMES);
        for ch in 0..2 {
            rig.input::<Audio>(0).unwrap().channel_mut(ch).fill(0.5);
            rig.input::<Audio>(1).unwrap().channel_mut(ch).fill(0.0);
        }
        rig.run(&mut comp, &block);
        block = block.next();
    }
    let untouched = rig.output::<Audio>(0).unwrap().channel(0)[FRAMES as usize - 1];
    assert!((untouched - 0.5).abs() < 1e-3, "silent key should not duck main: {untouched}");

    // Loud key -> main signal ducks strongly and meter history records GR.
    for _ in 0..8 {
        rig.clear_inputs(FRAMES);
        for ch in 0..2 {
            rig.input::<Audio>(0).unwrap().channel_mut(ch).fill(0.5);
            rig.input::<Audio>(1).unwrap().channel_mut(ch).fill(1.0);
        }
        rig.run(&mut comp, &block);
        block = block.next();
    }
    let ducked = rig.output::<Audio>(0).unwrap().channel(0)[FRAMES as usize - 1];
    assert!(ducked < 0.15, "loud key must duck main: {ducked}");
    let snap = meters.snapshot();
    assert!(snap.reduction_db[0] > 14.0, "meter snapshot should report GR: {snap:?}");
    let panel = meters.readings();
    assert_eq!(panel.gr_db, snap.reduction_db[0] as f32);
    assert_eq!(panel.history.last().unwrap().gr_db, panel.gr_db);
    assert_eq!(panel.history.len(), crate::METER_HISTORY_LEN);
}

#[test]
fn oversampling_latency_is_reported_and_matches_controller() {
    for (os_id, expected_os_lat) in [(0.0, 0_u32), (1.0, 11), (2.0, 17), (3.0, 20)] {
        let mut values = Values::default();
        values.0[comp::position(id::LOOKAHEAD).unwrap()] = 5.0; // 240 frames at 48 kHz
        values.0[comp::position(id::OVERSAMPLING).unwrap()] = os_id;
        let (controller, comp) = Comp::with_values(values, RATE, FRAMES);
        assert_eq!(comp.latency(), 240 + expected_os_lat);
        assert_eq!(controller.latency(), 240 + expected_os_lat);
    }
}

#[test]
fn synced_times_follow_the_displayed_note_even_beyond_the_free_knob_range() {
    let mut values = Values::default();
    for sync in [id::ATTACK_SYNC, id::RELEASE_SYNC, id::HOLD_SYNC] {
        values.0[comp::position(sync).unwrap()] = 1.0;
    }
    for (index, label) in comp::NOTE_LABELS.iter().enumerate() {
        let note = dsp_core::time::MusicalTime::from_index(index);
        assert_eq!(*label, note.label());
        for division in [id::ATTACK_NOTE, id::RELEASE_NOTE, id::HOLD_NOTE] {
            values.0[comp::position(division).unwrap()] = index as f64;
        }
        let config = crate::pro_c_config(&values, Some(30.0), 0.0, dynamics_dsp::comp::OversampleFactor::Off);
        let dynamics_dsp::comp::Model::ProC(c) = config.model else {
            panic!("expected compressor controls")
        };
        assert_eq!([c.attack_ms, c.release_ms, c.hold_ms], [note.millis_at(30.0); 3]);
        config
            .prepare(dynamics_dsp::comp::ProcessSpec::new(48_000.0, 128).unwrap())
            .unwrap();
    }
}

#[test]
fn timeline_bpm_drives_musical_note_synced_release() {
    use time::Samples;
    use transport::{Timeline, TimelineEvent};

    let run_at_bpm = |bpm: f64| -> f32 {
        let mut values = Values::default();
        values.0[comp::position(id::THRESHOLD).unwrap()] = -20.0;
        values.0[comp::position(id::RATIO).unwrap()] = 8.0;
        values.0[comp::position(id::KNEE).unwrap()] = 0.0;
        values.0[comp::position(id::ATTACK).unwrap()] = 0.5;
        values.0[comp::position(id::RELEASE_SYNC).unwrap()] = 1.0;
        // Eighth note at 240 BPM and at 60 BPM.
        values.0[comp::position(id::RELEASE_NOTE).unwrap()] = 9.0;

        let (controller, mut comp) = Comp::with_values(values, RATE, FRAMES);
        let mut rig = Rig::new(&comp, &FORMAT);
        let mut block = Block::new(0, FRAMES, RATE);
        let make_event = |pos: i64| TimelineEvent {
            offset: 0,
            position: Samples(pos),
            playing: true,
            bpm,
            quarters_past: 0.0,
            metronome: false,
            rate: 1.0,
            fraction: 0.0,
            looping: Default::default(),
            meter: Default::default(),
        };

        // Hit with full scale for 8 blocks to build deep GR.
        for n in 0..8 {
            rig.clear_inputs(FRAMES);
            for ch in 0..2 {
                rig.input::<Audio>(0).unwrap().channel_mut(ch).fill(1.0);
            }
            if let Some(tl) = rig.input::<Timeline>(2) {
                tl.push(make_event(n * i64::from(FRAMES)));
            }
            rig.run(&mut comp, &block);
            block = block.next();
        }
        // Release in silence for 20 blocks (~107 ms).
        for n in 8..28 {
            rig.clear_inputs(FRAMES);
            if let Some(tl) = rig.input::<Timeline>(2) {
                tl.push(make_event(n * i64::from(FRAMES)));
            }
            rig.run(&mut comp, &block);
            block = block.next();
        }
        controller.meters().snapshot().reduction_db[0] as f32
    };

    let gr_fast_bpm = run_at_bpm(240.0);
    let gr_slow_bpm = run_at_bpm(60.0);
    assert!(
        gr_fast_bpm < gr_slow_bpm - 2.0,
        "synced quarter-note release should recover faster at 240 BPM ({gr_fast_bpm:.2} dB) than 60 BPM ({gr_slow_bpm:.2} dB)"
    );
}

#[test]
fn a_parameter_it_doesnt_have_is_refused_by_name_and_number() {
    let (controller, _) = Comp::new(RATE, FRAMES);
    assert!(matches!(
        controller.set(&ParameterId::name("shimmer"), Normalized::new(0.5)),
        Err(CompError::NoSuchParameter { .. })
    ));
    assert!(controller.set_index(comp::PARAMETER_COUNT as u32, Normalized::new(0.5)).is_err());
    controller
        .set_index(comp::position(id::MIX).unwrap() as u32, Normalized::new(0.25))
        .unwrap();
    assert_eq!(controller.values().get(id::MIX), 0.25);
}

#[test]
fn a_slots_values_are_the_whole_truth_and_a_value_taken_off_goes_back_to_its_default() {
    let (controller, _) = Comp::new(RATE, FRAMES);
    let (mix, knee) = (comp::position(id::MIX).unwrap() as u32, comp::position(id::KNEE).unwrap() as u32);
    controller.set_all([
        (mix, Normalized::new(0.5)),
        (knee, Normalized::new(0.5)),
        (9_999, Normalized::new(0.1)),
    ]);
    assert_eq!((controller.values().get(id::MIX), controller.values().get(id::KNEE)), (0.5, 36.0));
    controller.set_all([(knee, Normalized::new(0.5))]);
    assert_eq!(controller.values().get(id::MIX), 1.0, "the contract's default mix");
}

#[test]
fn processing_allocates_nothing_while_another_thread_changes_its_parameters_and_profile() {
    let (controller, mut comp) = Comp::new(RATE, FRAMES);
    let done = Arc::new(AtomicBool::new(false));
    // Under load the entire render can otherwise finish before the
    // control thread is scheduled even once.
    let started = Arc::new(std::sync::Barrier::new(2));
    let turner = {
        let started = started.clone();
        let done = done.clone();
        thread::spawn(move || {
            let mut n = 0_u32;
            while !done.load(Ordering::Relaxed) {
                let value = Normalized::new(f64::from(n % 100) / 100.0);
                // Every parameter, the profile among them.
                let _ = controller.set_index(n % comp::PARAMETER_COUNT as u32, value);
                n += 1;
                if n == 1 {
                    started.wait();
                }
            }
            n
        })
    };
    let mut rig = Rig::new(&comp, &FORMAT);
    started.wait();
    let peak = architect::rt::assert_no_alloc(|| {
        let mut block = Block::new(0, FRAMES, RATE);
        let mut peak = 0.0_f32;
        for n in 0..4_000 {
            rig.clear_inputs(FRAMES);
            if let Some(sound) = rig.input::<Audio>(0) {
                for (k, sample) in sound.channel_mut(0).iter_mut().enumerate() {
                    *sample = input(n * FRAMES as usize + k, 0);
                }
            }
            rig.run(&mut comp, &block);
            peak = rig
                .output::<Audio>(0)
                .map_or(peak, |out| out.channel(0).iter().fold(peak, |p, s| p.max(s.abs())));
            block = block.next();
        }
        peak
    });
    done.store(true, Ordering::Relaxed);
    let changes = turner.join().unwrap();
    assert!(changes > 0 && peak > 0.0, "it played while {changes} changes were made");
}

/// Every profile, every parameter, each set to three values: the audio
/// thread allocates nothing in the blocks after.
#[test]
fn no_parameter_of_any_profile_allocates_on_the_audio_thread() {
    let mut allocated = Vec::new();
    let profile_at = comp::position(id::PROFILE).unwrap();
    for profile in 0..comp::profiles::PROFILES.len() {
        for index in 0..comp::PARAMETER_COUNT as u32 {
            for value in [0.0, 0.37, 1.0] {
                let mut values = Values::default();
                values.0[profile_at] = profile as f64;
                let (controller, mut comp) = Comp::with_values(values, RATE, FRAMES);
                let mut rig = Rig::new(&comp, &FORMAT);
                let mut block = Block::new(0, FRAMES, RATE);
                rig.clear_inputs(FRAMES);
                rig.run(&mut comp, &block);
                block = block.next();
                controller.set_index(index, Normalized::new(value)).expect("a compressor parameter");
                let ((), calls) = architect::rt::allocator_calls(|| {
                    for _ in 0..3 {
                        rig.clear_inputs(FRAMES);
                        rig.run(&mut comp, &block);
                        block = block.next();
                    }
                });
                if calls > 0 {
                    allocated.push(format!(
                        "{} {:?} = {value}: {calls}",
                        comp::profiles::PROFILES[profile].id,
                        comp::parameters()[index as usize].id
                    ));
                }
            }
        }
    }
    assert!(allocated.is_empty(), "{}", allocated.join("\n"));
}

#[test]
fn multiband_key_is_independent_and_linear_phase_reports_exact_latency_and_allocates_nothing() {
    let mut values = Values::default();
    for (name, v) in [
        ("bands", 5.),
        ("phase", 2.),
        ("lookahead", 1.),
        ("mb_scsrc_1", 1.),
        ("mb_threshold_1", -30.),
        ("mb_attack_1", 0.1),
    ] {
        values.0[comp::position(name).unwrap()] = v;
    }
    let (controller, mut processor) = Comp::with_values(values, RATE, FRAMES);
    let expected = 1024 + 48;
    assert_eq!(controller.latency(), expected);
    assert_eq!(processor.latency(), expected);
    let mut rig = Rig::new(&processor, &FORMAT);
    let mut block = Block::new(0, FRAMES, RATE);
    for n in 0..16 {
        rig.clear_inputs(FRAMES);
        if n == 0 {
            rig.input::<Audio>(0).unwrap().channel_mut(0)[0] = 0.01;
        }
        if n >= 6 {
            rig.input::<Audio>(1).unwrap().channel_mut(0).fill(0.5);
        }
        architect::rt::assert_no_alloc(|| rig.run(&mut processor, &block));
        if n == 4 {
            assert!((rig.output::<Audio>(0).unwrap().channel(0)[48] - 0.01).abs() < 1e-6);
        }
        block = block.next();
    }
    let meters = controller.meters().readings();
    assert!(meters.band_gr_db[0] > 10.);
    assert!(meters.band_gr_db[1..].iter().all(|v| v.abs() < 0.01));
    assert_eq!(meters.spectrum_db.len(), 96);
}

#[test]
fn bypass_rest_wakes_for_a_strip_meter_without_analyzer_and_allocates_nothing() {
    let (control, mut comp) = Comp::new(RATE, FRAMES);
    let mut rig = Rig::new(&comp, &FORMAT);
    let block = Block::new(0, FRAMES, RATE);
    rig.run(&mut comp, &block);
    assert!(architect::rt::assert_no_alloc(|| comp.skip_bypassed(true)));
    let _ = control.meters().readings();
    assert!(!comp.skip_bypassed(false));
    for _ in 0..140 {
        rig.run(&mut comp, &block);
    }
    assert!(architect::rt::assert_no_alloc(|| comp.skip_bypassed(true)));
}

#[test]
fn processor_group_returns_the_same_audio_and_published_meters_and_allocates_nothing() {
    use processor::{BatchLane, Direction, Inputs, Outputs, PortBuffer};
    let make = || Comp::new(RATE, FRAMES);
    let mut grouped = [make(), make()];
    let mut scalar = [make(), make()];
    let ports = |direction| {
        grouped[0]
            .1
            .ports()
            .iter()
            .filter(|p| p.direction == direction)
            .map(|p| PortBuffer::new(p.kind, &FORMAT))
            .collect::<Vec<_>>()
    };
    let mut ins = [ports(Direction::Input), ports(Direction::Input)];
    let mut outs = [ports(Direction::Output), ports(Direction::Output)];
    let mut expected = [ports(Direction::Output), ports(Direction::Output)];
    let batch = grouped[0].1.batch().unwrap();
    for pass in 0..12 {
        let block = Block::new(pass * 256, FRAMES, RATE);
        for k in 0..2 {
            for p in ins[k].iter_mut().chain(&mut outs[k]).chain(&mut expected[k]) {
                p.clear(FRAMES);
            }
            let dry = ins[k][0].get_mut::<Audio>().unwrap();
            for ch in 0..2 {
                for (i, v) in dry.channel_mut(ch).iter_mut().enumerate() {
                    *v = input(i + pass as usize * 256 + k * 77, ch);
                }
            }
            if pass == 4 && k == 1 {
                for c in [&scalar[k].0, &grouped[k].0] {
                    c.set(&ParameterId::name(id::THRESHOLD), Normalized::new(0.35)).unwrap();
                }
            }
            let _ = scalar[k].0.meters().readings();
            let _ = grouped[k].0.meters().readings();
            scalar[k]
                .1
                .process(&block, &Inputs::new(&ins[k]), &mut Outputs::new(&mut expected[k]));
        }
        let [a, b] = &mut grouped;
        let [l, r] = &mut outs;
        let mut lanes = [
            BatchLane {
                state: a.1.batch_state().unwrap(),
                inputs: Inputs::new(&ins[0]),
                outputs: Outputs::new(l),
            },
            BatchLane {
                state: b.1.batch_state().unwrap(),
                inputs: Inputs::new(&ins[1]),
                outputs: Outputs::new(r),
            },
        ];
        assert!(architect::rt::assert_no_alloc(|| (batch.run)(&block, &mut lanes)));
        for k in 0..2 {
            for ch in 0..2 {
                let x = outs[k][0].get::<Audio>().unwrap().channel(ch);
                let y = expected[k][0].get::<Audio>().unwrap().channel(ch);
                assert!(x.iter().zip(y).all(|(a, b)| a.to_bits() == b.to_bits()));
            }
            assert_eq!(scalar[k].1.stage.heard, grouped[k].1.stage.heard);
            assert_eq!(scalar[k].0.meters().readings(), grouped[k].0.meters().readings());
        }
    }
}

#[test]
fn processor_group_excludes_vocal_from_the_plan_and_rechecks_after_an_edit() {
    let (_, mut comp) = Comp::new(RATE, FRAMES);
    assert!(comp.batch().is_some());
    let mut config = comp.stage.chain.pro_c_config();
    let crate::Model::ProC(c) = &mut config.model else {
        panic!("expected Clean")
    };
    c.style = comp::CompressionStyle::Vocal;
    comp.stage.chain.apply_pro_c(config);
    assert!(comp.batch().is_none());
    assert!(comp.batch_state().is_none());
}

#[test]
fn opening_automation_overrides_the_slot_before_the_first_sample() {
    let list = comp::parameters();
    let mut values = Values::default();
    let (control, mut processor) = Comp::new(RATE, FRAMES);
    let at = comp::position(id::THRESHOLD).unwrap();
    control.set_index(at as u32, list[at].normalize(-35.)).unwrap();
    for (key, value) in [(id::THRESHOLD, 0.), (id::OUTPUT_LEVEL, -9.), (id::INPUT_PAN, 0.3)] {
        let index = comp::position(key).unwrap();
        let position = list[index].normalize(value);
        processor.automate(0, index as u32, position.get());
        values.0[index] = list[index].plain(position);
    }
    let (_control, mut reference) = Comp::with_values(values, RATE, FRAMES);
    let play = |effect: &mut crate::CompProcessor| {
        let mut rig = Rig::new(effect, &FORMAT);
        rig.clear_inputs(FRAMES);
        for channel in 0..2 {
            for (n, sample) in rig.input::<Audio>(0).unwrap().channel_mut(channel).iter_mut().enumerate() {
                *sample = input(n, channel);
            }
        }
        rig.run(effect, &Block::new(0, FRAMES, RATE));
        let out = rig.output::<Audio>(0).unwrap();
        [out.channel(0).to_vec(), out.channel(1).to_vec()]
    };
    assert_eq!(play(&mut processor), play(&mut reference));
}

#[test]
fn level_on_landing_matches_a_sustained_signal_even_at_a_zero_crossing_and_allocates_nothing() {
    let (_controller, mut effect) = Comp::new(RATE, FRAMES);
    let mut rig = Rig::new(&effect, &FORMAT);
    let mut block = Block::new(0, 128, RATE);
    let mut previous = 0.;
    for i in 0..=401 {
        rig.clear_inputs(128);
        let zeros = usize::from(i == 401);
        for c in 0..2 {
            rig.input::<Audio>(0).unwrap().channel_mut(c)[zeros..128].fill(0.75);
        }
        architect::rt::assert_no_alloc(|| {
            if i >= 400 {
                effect.restart_dynamics(true);
            }
            rig.run(&mut effect, &block);
        });
        let y = &rig.output::<Audio>(0).unwrap().channel(0)[..128];
        if i >= 400 {
            assert!(previous > 0.);
            assert!(y[..zeros].iter().all(|&x| x == 0.));
            assert!(y[zeros..].iter().all(|&x| x == previous), "{previous} -> {}", y[zeros]);
        }
        previous = y[127];
        block = block.next();
    }
}
