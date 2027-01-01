//! `process`, called by hand: the EQ on the engine plays exactly what
//! eq-dsp's stage plays called directly, parameter and model changes
//! included; its declared latency is what an impulse measures; nothing is
//! allocated on the audio thread while another thread changes its
//! parameters, nor after any parameter of any model is set; and a slot's
//! list of values is the whole truth.

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
};

use crate::{Eq, EqError, Values};
use audio::Audio;
use eq::id;
use parameters::{Normalized, ParameterId};
use processor::{Format, Processor, Rig};
use time::{Block, SampleRate};

architect::rt::count_allocations!();

const RATE: SampleRate = SampleRate::constant(48_000);
const FRAMES: u32 = 256;
/// Blocks enough for a look at the readings to have run out, and one more
/// with nobody looking.
const PAST_A_LOOK: u64 = (dsp_core::audio::watched::look_frames(48_000.0) / FRAMES + 2) as u64;
const FORMAT: Format = Format {
    max_frames: FRAMES,
    channels: 2,
    events: 8,
};

/// Bursts of a ramp and silence, different per side.
fn input(n: usize, channel: usize) -> f32 {
    if (n / 2_000) % 3 == 2 {
        0.0
    } else {
        (((n * 13 + channel * 7) % 97) as f32 / 97.0 - 0.5) * 0.5
    }
}

/// Model `index`'s normalized value.
fn model(index: usize) -> f64 {
    index as f64 / (eq::MODELS.len() - 1) as f64
}

fn band(field: &str, band: usize) -> String {
    eq::band_id(field, band)
}

/// Run `blocks` blocks through the engine's EQ, setting `changes`
/// (block, parameter, normalized value) before their block.
fn through_the_engine(blocks: usize, changes: &[(usize, &str, f64)]) -> [Vec<f32>; 2] {
    let (controller, mut eq) = Eq::new(RATE, FRAMES);
    let mut rig = Rig::new(&eq, &FORMAT);
    let mut out = [Vec::new(), Vec::new()];
    let mut block = Block::new(0, FRAMES, RATE);
    for n in 0..blocks {
        for (_, name, value) in changes.iter().filter(|(at, ..)| *at == n) {
            controller
                .set(&ParameterId::name(*name), Normalized::new(*value))
                .expect("an eq parameter");
        }
        rig.clear_inputs(FRAMES);
        let sound = rig.input::<Audio>(0).expect("a sound in");
        for channel in 0..2 {
            for (k, sample) in sound.channel_mut(channel).iter_mut().enumerate() {
                *sample = input(n * FRAMES as usize + k, channel);
            }
        }
        rig.run(&mut eq, &block);
        let played = rig.output::<Audio>(0).expect("a sound out");
        for (channel, out) in out.iter_mut().enumerate() {
            out.extend_from_slice(played.channel(channel));
        }
        block = block.next();
    }
    out
}

/// The same, through eq-dsp's stage called directly: the values written in
/// where anything changes.
fn by_hand(blocks: usize, changes: &[(usize, &str, f64)]) -> [Vec<f32>; 2] {
    let mut values = Values::default();
    let mut stage = crate::stage(&values, RATE, FRAMES);
    let parameters = eq::parameters();
    let mut out = [Vec::new(), Vec::new()];
    for n in 0..blocks {
        let before = values;
        for (_, name, value) in changes.iter().filter(|(at, ..)| *at == n) {
            let at = eq::position(name).expect("an eq parameter");
            values.0[at] = parameters[at].plain(Normalized::new(*value));
        }
        if values != before {
            crate::sync(&mut stage, &values);
        }
        let range = n * FRAMES as usize..(n + 1) * FRAMES as usize;
        let mut left: Vec<f64> = range.clone().map(|k| f64::from(input(k, 0))).collect();
        let mut right: Vec<f64> = range.map(|k| f64::from(input(k, 1))).collect();
        stage.process(&mut left, &mut right);
        out[0].extend(left.iter().map(|s| *s as f32));
        out[1].extend(right.iter().map(|s| *s as f32));
    }
    out
}

#[test]
fn the_places_it_reads_are_the_contracts() {
    for (at, name) in crate::places() {
        assert_eq!(eq::position(name), Some(at), "{name}");
    }
}

#[test]
fn it_plays_what_eq_dsp_plays_called_directly_through_parameter_and_model_changes() {
    let (gain_1, gain_3, on_3) = (band(id::BAND_GAIN, 0), band(id::BAND_GAIN, 2), band(id::BAND_ON, 2));
    let (freq_3, range_3, place_3) = (band(id::BAND_FREQ, 2), band(id::BAND_DYN_RANGE, 2), band(id::BAND_PLACEMENT, 2));
    let changes = [
        (5, &*gain_1, 0.8),
        (10, &*on_3, 1.0),
        (10, &*gain_3, 0.2),
        (15, &*freq_3, 0.6),
        (20, &*range_3, 0.2),
        (25, &*place_3, 0.75),
        (30, id::OUTPUT, 0.4),
        (35, id::MODEL, model(1)),
        (38, id::PULTEC_LOW_BOOST, 0.7),
        (45, id::MODEL, model(2)),
        (48, id::NEVE_MID_FREQ, 0.5),
        (48, id::NEVE_MID_GAIN, 0.9),
        (55, id::MODEL, model(3)),
        (58, id::API_HIGH_GAIN, 0.2),
        (62, id::MODEL, model(4)),
        (64, id::SSL_LMF_GAIN, 0.8),
        (68, id::MODEL, model(5)),
        (72, id::MODEL, 0.0),
        (74, id::CHARACTER, 1.0),
    ];
    let engine = through_the_engine(80, &changes);
    let direct = by_hand(80, &changes);
    assert!(engine[0].iter().any(|s| s.abs() > 1e-4), "it played");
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

/// Where an impulse comes out of `eq`, in frames after it went in.
fn impulse_lands(eq: &mut crate::EqProcessor, blocks: usize) -> usize {
    let mut rig = Rig::new(&*eq, &FORMAT);
    let mut heard = Vec::new();
    let mut block = Block::new(0, FRAMES, RATE);
    for n in 0..blocks {
        rig.clear_inputs(FRAMES);
        if n == 1 {
            for channel in 0..2 {
                rig.input::<Audio>(0).unwrap().channel_mut(channel)[100] = 1.0;
            }
        }
        rig.run(eq, &block);
        heard.extend_from_slice(rig.output::<Audio>(0).unwrap().channel(0));
        block = block.next();
    }
    let peak = heard
        .iter()
        .enumerate()
        .fold((0, 0.0_f32), |best, (k, s)| if s.abs() > best.1 { (k, s.abs()) } else { best });
    peak.0 - (FRAMES as usize + 100)
}

#[test]
fn its_declared_latency_is_what_an_impulse_measures() {
    let (_, mut eq) = Eq::new(RATE, FRAMES);
    assert_eq!(eq.latency(), 0);
    assert_eq!(impulse_lands(&mut eq, 4), 0);
}

#[test]
fn a_spectral_band_from_the_start_declares_its_stft_and_the_impulse_lands_there() {
    let mut values = Values::default();
    for (field, value) in [(id::BAND_ON, 1.0), (id::BAND_SPECTRAL, 1.0), (id::BAND_DYN_RANGE, -6.0)] {
        values.0[eq::band_position(2, field).unwrap()] = value;
    }
    let (_, mut eq) = Eq::with_values(values, RATE, FRAMES);
    assert!(eq.latency() > 0, "a spectral band delays");
    let blocks = eq.latency() as usize / FRAMES as usize + 4;
    assert_eq!(impulse_lands(&mut eq, blocks), eq.latency() as usize);
}

#[test]
fn a_parameter_it_doesnt_have_is_refused_by_name_and_number() {
    let (controller, _) = Eq::new(RATE, FRAMES);
    assert!(matches!(
        controller.set(&ParameterId::name("shimmer"), Normalized::new(0.5)),
        Err(EqError::NoSuchParameter { .. })
    ));
    assert!(controller.set_index(eq::PARAMETER_COUNT as u32, Normalized::new(0.5)).is_err());
    controller
        .set_index(eq::position(id::OUTPUT).unwrap() as u32, Normalized::new(0.75))
        .unwrap();
    assert_eq!(controller.values().get(id::OUTPUT), 18.0);
}

#[test]
fn a_slots_values_are_the_whole_truth_and_a_value_taken_off_goes_back_to_its_default() {
    let (controller, _) = Eq::new(RATE, FRAMES);
    let (output, gain) = (
        eq::position(id::OUTPUT).unwrap() as u32,
        eq::band_position(0, id::BAND_GAIN).unwrap() as u32,
    );
    controller.set_all([
        (output, Normalized::new(1.0)),
        (gain, Normalized::new(1.0)),
        (9_999, Normalized::new(0.1)),
    ]);
    assert_eq!(
        (controller.values().get(id::OUTPUT), controller.values().band(0, id::BAND_GAIN)),
        (36.0, 30.0)
    );
    controller.set_all([(gain, Normalized::new(1.0))]);
    assert_eq!(controller.values().get(id::OUTPUT), 0.0, "the contract's default output");
}

#[test]
fn processing_allocates_nothing_while_another_thread_changes_its_parameters_and_model() {
    let (controller, mut eq) = Eq::new(RATE, FRAMES);
    let done = Arc::new(AtomicBool::new(false));
    let turner = {
        let done = done.clone();
        thread::spawn(move || {
            let mut n = 0_u32;
            while !done.load(Ordering::Relaxed) {
                let value = Normalized::new(f64::from(n % 100) / 100.0);
                // Every parameter, the model among them.
                let _ = controller.set_index(n % eq::PARAMETER_COUNT as u32, value);
                n += 1;
            }
            n
        })
    };
    let mut rig = Rig::new(&eq, &FORMAT);
    let peak = architect::rt::assert_no_alloc(|| {
        let mut block = Block::new(0, FRAMES, RATE);
        let mut peak = 0.0_f32;
        for n in 0..2_000 {
            rig.clear_inputs(FRAMES);
            if let Some(sound) = rig.input::<Audio>(0) {
                for (k, sample) in sound.channel_mut(0).iter_mut().enumerate() {
                    *sample = input(n * FRAMES as usize + k, 0);
                }
            }
            rig.run(&mut eq, &block);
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

/// Every model; every stage parameter and every parameter of the first,
/// second and last band (the rest are the same code), each set to three
/// values: the audio thread allocates nothing in the block after, nor in
/// the block after it goes back.
#[test]
fn no_parameter_of_any_model_allocates_on_the_audio_thread() {
    let mut measured: Vec<u32> = (1..eq::STAGE_PARAMETERS as u32).collect();
    for b in [0, 1, eq::BANDS - 1] {
        measured.extend(eq::BAND_IDS.iter().map(|field| eq::band_position(b, field).unwrap() as u32));
    }
    measured.extend((eq::STAGE_PARAMETERS + eq::BANDS * eq::BAND_PARAMETERS) as u32..eq::PARAMETER_COUNT as u32);
    let mut allocated = Vec::new();
    for m in 0..eq::MODELS.len() {
        let mut values = Values::default();
        values.0[0] = m as f64;
        let (controller, mut eq) = Eq::with_values(values, RATE, FRAMES);
        let mut rig = Rig::new(&eq, &FORMAT);
        let mut block = Block::new(0, FRAMES, RATE);
        let mut run = |rig: &mut Rig, eq: &mut crate::EqProcessor| {
            let ((), calls) = architect::rt::allocator_calls(|| {
                rig.clear_inputs(FRAMES);
                if let Some(sound) = rig.input::<Audio>(0) {
                    for (k, sample) in sound.channel_mut(0).iter_mut().enumerate() {
                        *sample = input(k, 0);
                    }
                }
                rig.run(eq, &block);
            });
            block = block.next();
            calls
        };
        run(&mut rig, &mut eq);
        let model = (0, Normalized::new(model(m)));
        for &index in &measured {
            for value in [0.0, 0.37, 1.0] {
                controller.set_all([model, (index, Normalized::new(value))]);
                let set = run(&mut rig, &mut eq);
                controller.set_all([model]);
                let back = run(&mut rig, &mut eq);
                if set + back > 0 {
                    allocated.push(format!(
                        "{} {:?} = {value}: {set} then {back}",
                        eq::MODELS[m].id,
                        eq::parameters()[index as usize].id
                    ));
                }
            }
        }
    }
    assert!(allocated.is_empty(), "{}", allocated.join("\n"));
}

/// In a graph (once it has compensated a latency) a band turning spectral
/// waits, playing as before at the old latency, until the graph
/// compensates the new one; then the impulse lands there. Run by hand
/// (never compensated) it moves at once (the test above).
#[test]
fn in_a_graph_a_band_turning_spectral_waits_for_its_latency_to_be_compensated() {
    let (controller, mut eq) = Eq::new(RATE, FRAMES);
    eq.compensate(0);
    let set = |field: &str, value: f64| {
        let at = eq::band_position(2, field).unwrap();
        controller.set_index(at as u32, eq::parameters()[at].normalize(value)).unwrap();
    };
    set(id::BAND_ON, 1.0);
    set(id::BAND_DYN_RANGE, -6.0);
    set(id::BAND_SPECTRAL, 1.0);
    let wanted = controller.latency();
    assert!(wanted > 0, "the controller asks for the spectral latency");
    assert_eq!(impulse_lands(&mut eq, 4), 0, "not compensated yet: as before");
    assert_eq!(eq.latency(), 0);
    eq.compensate(wanted);
    assert_eq!(eq.latency(), wanted);
    let blocks = wanted as usize / FRAMES as usize + 4;
    assert_eq!(impulse_lands(&mut eq, blocks), wanted as usize);
}

#[test]
fn phase_mode_declares_exact_latency_and_waits_for_graph_compensation() {
    let (controller, mut eq) = Eq::new(RATE, FRAMES);
    eq.compensate(0);
    let params = eq::parameters();
    let set_param = |name: &str, plain: f64| {
        let at = eq::position(name).unwrap();
        controller.set_index(at as u32, params[at].normalize(plain)).unwrap();
    };

    // Switch to Natural Phase (37 samples latency).
    set_param(id::PHASE_MODE, 1.0);
    assert_eq!(controller.latency(), 37);
    assert_eq!(impulse_lands(&mut eq, 4), 0, "held back until graph compensates");
    eq.compensate(37);
    assert_eq!(eq.latency(), 37);
    assert_eq!(impulse_lands(&mut eq, 4), 37);

    // Switch to Linear Phase Low (3072 samples latency).
    set_param(id::PHASE_MODE, 2.0);
    set_param(id::LINEAR_PHASE_RES, 0.0);
    assert_eq!(controller.latency(), 3072);
    assert_eq!(eq.latency(), 37, "still at previous compensated latency");
    eq.compensate(3072);
    assert_eq!(eq.latency(), 3072);
    let blocks = 3072 / FRAMES as usize + 8;
    assert_eq!(impulse_lands(&mut eq, blocks), 3072);
}

#[test]
fn a_routed_key_reaches_the_analyzer_without_allocating_or_leaking_into_the_mix() {
    let (controller, processor) = Eq::new(RATE, FRAMES);
    let mut processor = processor.with_sidechain();
    let mut rig = Rig::new(&processor, &FORMAT);
    let analyzer = controller.analyzer();
    let (peer, _other) = Eq::new(RATE, FRAMES);
    peer.analyzer().set_label("Backing vocals");
    assert!(controller.instances().contains(&(peer.analyzer().id(), "Backing vocals".into())));
    assert!(!controller.instances().iter().any(|(id, _)| *id == analyzer.id()));
    let peer_id = peer.analyzer().id();
    drop(peer);
    assert!(!controller.instances().iter().any(|(id, _)| *id == peer_id));
    analyzer.set_settings(eq_dsp::analyzer::AnalyzerSettings {
        show_external: true,
        show_collisions: true,
        freeze: true,
        ..Default::default()
    });
    let mut block = Block::new(0, FRAMES, RATE);
    for _ in 0..32 {
        rig.clear_inputs(FRAMES);
        for channel in 0..2 {
            for (i, sample) in rig.input::<Audio>(1).unwrap().channel_mut(channel).iter_mut().enumerate() {
                *sample = (std::f32::consts::TAU * i as f32 / 32.0).sin();
            }
        }
        architect::rt::assert_no_alloc(|| rig.run(&mut processor, &block));
        assert!(rig.output::<Audio>(0).unwrap().channel(0).iter().all(|x| *x == 0.0));
        block = block.next();
    }
    analyzer.tick(60.0);
    let snap = analyzer.snapshot();
    assert!(snap.ext_db.iter().any(|v| *v > -60.0));
    assert!(snap.collision.iter().all(|v| *v == 0.0));
}

#[test]
fn scheduled_edits_and_learned_cc_land_on_the_exact_sample_without_allocating() {
    let (controller, processor) = Eq::new(RATE, FRAMES);
    let mut processor = processor.with_sidechain().with_midi();
    let mut rig = Rig::new(&processor, &FORMAT);
    let output = eq::position(id::OUTPUT).unwrap();
    let params = eq::parameters();
    let minus_six = params[output].normalize(-6.);
    controller.schedule(1017, output, minus_six).unwrap();
    assert_eq!(controller.schedule(1016, output, minus_six), Err(EqError::OutOfOrder));
    controller.schedule(1256, output, params[output].normalize(0.)).unwrap();
    assert!(controller.learn_midi(Some(output)));
    // Each change starts on its sample, and glides there.
    let mut level = dsp_core::Glide::new(f64::from(RATE.hz()));
    for start in [1000, 1256] {
        rig.clear_inputs(FRAMES);
        rig.input::<Audio>(0).unwrap().channel_mut(0).fill(1.);
        if start == 1000 {
            let midi = rig.input::<midi::Midi>(2).unwrap();
            midi.push(midi::MidiEvent {
                offset: 75,
                bytes: [0xb2, 7, 0],
                turn: None,
            });
            midi.push(midi::MidiEvent {
                offset: 80,
                bytes: [0xb1, 7, 127],
                turn: None,
            });
            midi.push(midi::MidiEvent {
                offset: 145,
                bytes: [0xb2, 7, 127],
                turn: None,
            });
        }
        architect::rt::assert_no_alloc(|| rig.run(&mut processor, &Block::new(start, FRAMES, RATE)));
        for (i, &sample) in rig.output::<Audio>(0).unwrap().channel(0).iter().enumerate() {
            let db = match (start, i) {
                (1000, 17..75) => -6.,
                (1000, 75..145) => params[output].min,
                (1000, 145..) => params[output].max,
                _ => 0.,
            };
            let expected = level.next(eq_dsp::stage::output_gain(db)) as f32;
            assert!((sample - expected).abs() < 1e-5, "{start} + {i}: {sample}, expected {expected}");
        }
    }
    assert_eq!(
        controller.schedule(2000, eq::position(id::PHASE_MODE).unwrap(), minus_six),
        Err(EqError::NotAutomatable)
    );
}

#[test]
fn peer_edits_do_not_allocate_or_keep_the_processor_registered() {
    let (peer, mut processor) = Eq::new(RATE, FRAMES);
    let id = peer.analyzer().id();
    let remote = eq_dsp::analyzer::sharing::controls(id).unwrap();
    let output = eq::position(id::OUTPUT).unwrap();
    assert!(!(remote.set)(output, f64::NAN));
    assert!((remote.set)(output, -6.));
    assert_eq!((remote.values)().0[output], -6.);
    let mut rig = Rig::new(&processor, &FORMAT);
    rig.clear_inputs(FRAMES);
    rig.input::<Audio>(0).unwrap().channel_mut(0).fill(1.);
    architect::rt::assert_no_alloc(|| rig.run(&mut processor, &Block::new(0, FRAMES, RATE)));
    assert!((rig.output::<Audio>(0).unwrap().channel(0)[0] - 0.5011872).abs() < 1e-5);
    drop(peer);
    assert!(eq_dsp::analyzer::sharing::controls(id).is_none());
}

#[test]
fn filtering_only_the_selected_height_speaker_does_not_allocate() {
    let layout = crate::Layout::Atmos714;
    let mut values = Values::default();
    for (field, value) in [(id::BAND_ON, 1.), (id::BAND_GAIN, 9.), (id::BAND_FREQ, 1500.)] {
        values.0[eq::band_position(2, field).unwrap()] = value;
    }
    let (controller, mut processor) = Eq::multichannel(layout, values, RATE, FRAMES);
    assert_eq!(controller.speakers()[8], "Ltf");
    assert!(!controller.select_speakers(2, 1 << 12));
    assert!(controller.select_speakers(2, 1 << 8));
    let mut rig = Rig::new(&processor, &Format { channels: 12, ..FORMAT });
    for block in 0..8 {
        rig.clear_inputs(FRAMES);
        for ch in 0..12 {
            for (i, sample) in rig.input::<Audio>(0).unwrap().channel_mut(ch).iter_mut().enumerate() {
                *sample = 0.1 * (i as f32 * std::f32::consts::TAU / 32.).sin();
            }
        }
        architect::rt::assert_no_alloc(|| rig.run(&mut processor, &Block::new(block * 256, FRAMES, RATE)));
    }
    let out = rig.output::<Audio>(0).unwrap();
    for ch in 0..12 {
        let peak = out.channel(ch).iter().map(|v| v.abs()).fold(0., f32::max);
        if ch == 8 {
            assert!(peak > 0.23, "{peak}");
        } else {
            assert!((peak - 0.1).abs() < 0.001, "{ch} {peak}");
        }
    }
}

#[test]
fn seeking_cancels_future_edits_and_a_lane_survives_unrelated_controls() {
    let (controller, mut processor) = Eq::new(RATE, FRAMES);
    let mut rig = Rig::new(&processor, &FORMAT);
    let output = eq::position(id::OUTPUT).unwrap();
    let params = eq::parameters();
    controller.schedule(10000, output, params[output].normalize(3.)).unwrap();
    rig.clear_inputs(FRAMES);
    rig.run(&mut processor, &Block::new(0, FRAMES, RATE));
    controller.cancel_automation();
    controller.schedule(5, output, params[output].normalize(-6.)).unwrap();
    rig.run(&mut processor, &Block::new(0, FRAMES, RATE));
    controller.set(&ParameterId::name("freq_1"), Normalized::new(0.3)).unwrap();
    rig.run(&mut processor, &Block::new(10000, FRAMES, RATE));
    assert!((controller.values().0[output] + 6.).abs() < 1e-6);
    let remote = eq_dsp::analyzer::sharing::controls(controller.analyzer().id()).unwrap();
    assert_eq!((remote.timing)(), (10256, 0, 48000.));
    controller.set_index(output as u32, params[output].normalize(0.)).unwrap();
    rig.run(&mut processor, &Block::new(10256, FRAMES, RATE));
    assert!(controller.values().0[output].abs() < 1e-6);
}

#[test]
fn a_full_automation_queue_reports_backpressure() {
    let (controller, _processor) = Eq::new(RATE, FRAMES);
    let output = eq::position(id::OUTPUT).unwrap();
    for frame in 0..1024 {
        controller.schedule(frame, output, Normalized::new(0.5)).unwrap();
    }
    assert_eq!(controller.schedule(1024, output, Normalized::new(0.5)), Err(EqError::Busy));
}

#[test]
fn merging_host_lanes_in_frame_order_does_not_allocate() {
    let (_, mut processor) = Eq::new(RATE, FRAMES);
    let mut rig = Rig::new(&processor, &FORMAT);
    let output = eq::position(id::OUTPUT).unwrap();
    let invert = eq::position(id::PHASE_INVERT).unwrap();
    let parameters = eq::parameters();
    rig.clear_inputs(FRAMES);
    rig.input::<Audio>(0).unwrap().channel_mut(0).fill(1.);
    architect::rt::assert_no_alloc(|| {
        for i in 0..256 {
            let db = -(i as f64) / 32.;
            processor.automate(500 + i, output as u32, parameters[output].normalize(db).get());
        }
        processor.automate(537, invert as u32, 1.);
        processor.automate(624, invert as u32, 0.);
        processor.automate(630, u32::MAX, 0.);
        rig.run(&mut processor, &Block::new(500, FRAMES, RATE));
    });
    let mut level = dsp_core::Glide::new(f64::from(RATE.hz()));
    for (i, &v) in rig.output::<Audio>(0).unwrap().channel(0).iter().enumerate() {
        let sign = if (37..124).contains(&i) { -1. } else { 1. };
        let expected = sign * level.next(eq_dsp::stage::output_gain(-(i as f64) / 32.)) as f32;
        assert!((v - expected).abs() < 1e-6, "{i}: {v} != {expected}");
    }
}

#[test]
fn aligning_surround_speakers_to_the_spectral_center_does_not_allocate() {
    let mut values = Values::default();
    for (field, value) in [(id::BAND_ON, 1.), (id::BAND_SPECTRAL, 1.), (id::BAND_DYN_RANGE, -6.)] {
        values.0[eq::band_position(2, field).unwrap()] = value;
    }
    let (controller, mut processor) = Eq::multichannel(crate::Layout::Surround51, values, RATE, FRAMES);
    assert!(controller.select_speakers(2, 1 << 2));
    let mut rig = Rig::new(&processor, &Format { channels: 6, ..FORMAT });
    let mut peaks = [(0f32, 0u32); 6];
    for n in 0..20 {
        rig.clear_inputs(FRAMES);
        if n == 0 {
            for ch in 0..6 {
                rig.input::<Audio>(0).unwrap().channel_mut(ch)[0] = 0.25;
            }
        }
        architect::rt::assert_no_alloc(|| rig.run(&mut processor, &Block::new(u64::from(n * FRAMES), FRAMES, RATE)));
        for (ch, peak) in peaks.iter_mut().enumerate() {
            for (i, sample) in rig.output::<Audio>(0).unwrap().channel(ch).iter().enumerate() {
                if sample.abs() > peak.0 {
                    *peak = (sample.abs(), n * FRAMES + i as u32);
                }
            }
        }
    }
    assert_eq!(processor.latency(), 4095);
    for (ch, (level, at)) in peaks.into_iter().enumerate() {
        assert!(level > 0.01, "silent speaker {ch}");
        assert_eq!(at, processor.latency(), "speaker {ch}");
    }
}

#[test]
fn loaded_slot_prepares_named_and_numbered_values_before_the_first_callback() {
    let params = std::collections::BTreeMap::from([
        ("1".to_owned(), 0.75),
        (band(id::BAND_SPECTRAL, 2), 1.0),
        (band(id::BAND_ON, 2), 1.0),
        (band(id::BAND_DYN_RANGE, 2), -6.0),
    ]);
    let (controller, processor) = Eq::from_slot(&params, RATE, FRAMES);
    assert_eq!(processor.latency(), 4095);
    assert_eq!(controller.values().get(id::OUTPUT), 18.0);
    assert!((controller.values().band(2, id::BAND_DYN_RANGE) + 6.0).abs() < 1e-9);
}

/// Blocks of a tone at `level` through `eq`.
fn play_tone(eq: &mut crate::EqProcessor, rig: &mut Rig, from: u64, blocks: u64, hz: f32, level: f32) {
    for n in from..from + blocks {
        rig.clear_inputs(FRAMES);
        for channel in 0..2 {
            for (i, sample) in rig.input::<Audio>(0).unwrap().channel_mut(channel).iter_mut().enumerate() {
                let at = (n * u64::from(FRAMES)) as usize + i;
                *sample = level * (std::f32::consts::TAU * hz * at as f32 / 48_000.0).sin();
            }
        }
        architect::rt::assert_no_alloc(|| rig.run(eq, &Block::new(n * u64::from(FRAMES), FRAMES, RATE)));
    }
}

fn with(set: &[(&str, usize, f64)]) -> Values {
    let mut values = Values::default();
    for (field, band, value) in set {
        let at = eq::position(&eq::band_id(field, *band)).or_else(|| eq::position(field)).unwrap();
        values.0[at] = *value;
    }
    values
}

/// Bypassed is exactly the band switched off, latency included; its being
/// in use is kept.
#[test]
fn a_bypassed_band_is_heard_as_one_switched_off() {
    let band = [(id::BAND_FREQ, 2, 1_000.0), (id::BAND_GAIN, 2, 12.0), (id::BAND_DYN_RANGE, 2, -6.0)];
    let play = |extra: &[(&str, usize, f64)]| {
        let (_, mut eq) = Eq::with_values(with(&[&band[..], extra].concat()), RATE, FRAMES);
        let mut rig = Rig::new(&eq, &FORMAT);
        play_tone(&mut eq, &mut rig, 0, 20, 1_000.0, 0.25);
        (rig.output::<Audio>(0).unwrap().channel(0).to_vec(), eq.latency())
    };
    let bypassed = play(&[(id::BAND_ON, 2, 1.0), (id::BAND_BYPASS, 2, 1.0)]);
    let off = play(&[(id::BAND_ON, 2, 0.0)]);
    let heard = play(&[(id::BAND_ON, 2, 1.0)]);
    assert_eq!(bypassed, off);
    assert_ne!(heard, off);
    // A bypassed spectral band asks for no latency.
    let spectral = [(id::BAND_ON, 2, 1.0), (id::BAND_SPECTRAL, 2, 1.0)];
    assert!(play(&spectral).1 > 0);
    assert_eq!(play(&[&spectral[..], &[(id::BAND_BYPASS, 2, 1.0)]].concat()).1, 0);
    let (controller, _eq) = Eq::with_values(with(&spectral), RATE, FRAMES);
    let at = eq::bypass_position(2);
    assert_eq!(controller.schedule(0, at, Normalized::new(1.0)), Err(EqError::NotAutomatable));
}

/// What a panel draws: the band's moved gain, the level that moves it and
/// the threshold it's held against, and the spectra; nothing measured
/// until it looks, and nothing once it's gone.
#[test]
fn a_reader_sees_a_bands_gain_move_and_nothing_is_measured_unread() {
    let dynamic = [
        (id::BAND_ON, 2, 1.0),
        (id::BAND_GAIN, 2, 3.0),
        (id::BAND_DYN_RANGE, 2, -9.0),
        (id::BAND_DYN_AUTO, 2, 0.0),
        (id::BAND_DYN_THRESHOLD, 2, -40.0),
        (id::BAND_ON, 3, 1.0),
        (id::BAND_GAIN, 3, 4.0),
        (id::BAND_FREQ, 3, 8_000.0),
        (id::BAND_GAIN, 4, 5.0),
        (id::ANALYZER_TILT, 0, 0.0),
        (id::ANALYZER_RESOLUTION, 0, 2.0),
    ];
    let (controller, mut eq) = Eq::with_values(with(&dynamic), RATE, FRAMES);
    let reader = controller.reader();
    let mut rig = Rig::new(&eq, &FORMAT);
    let _primed = reader.read();
    play_tone(&mut eq, &mut rig, 0, 100, 1_000.0, 0.5);
    let seen = reader.read();
    assert!((seen.trigger_db[2] + 6.0).abs() < 1.0, "a half-scale tone: {}", seen.trigger_db[2]);
    assert_eq!(seen.threshold_db[2], -40.0);
    assert!((seen.gain_db[2] + 6.0).abs() < 0.2, "3 dB moved 9 down: {}", seen.gain_db[2]);
    assert_eq!((seen.gain_db[3], seen.trigger_db[3]), (4.0, -120.0), "static");
    assert_eq!(seen.gain_db[4], 0.0, "not in use");
    let peak = |db: &[f32]| (0..db.len()).max_by(|a, b| db[*a].total_cmp(&db[*b])).unwrap() as f32;
    let hz = |point: f32| 20.0 * 1000_f32.powf(point / (crate::SPECTRUM_BINS - 1) as f32);
    assert!((hz(peak(&seen.input_db)) / 1_000.0 - 1.0).abs() < 0.06);
    assert!(seen.sidechain_db.iter().all(|db| *db < -80.0), "no key");
    assert_eq!(controller.analyzer().settings().resolution, eq_dsp::analyzer::Resolution::High);
    let feeds = seen.feeds();
    assert_eq!(feeds.len(), 3 + 3 * eq::BANDS);
    assert!(feeds.contains(&("band_gain_4".into(), vec![4.0])));

    // Unread for longer than a look lasts, it stops measuring: a new gain
    // isn't seen.
    play_tone(&mut eq, &mut rig, 100, PAST_A_LOOK, 1_000.0, 0.5);
    let after = 100 + PAST_A_LOOK;
    let gain = eq::band_position(3, id::BAND_GAIN).unwrap();
    controller.set_index(gain as u32, eq::parameters()[gain].normalize(-2.0)).unwrap();
    play_tone(&mut eq, &mut rig, after, 4, 1_000.0, 0.5);
    assert_eq!(reader.read().gain_db[3], 4.0, "nothing measured since");
    play_tone(&mut eq, &mut rig, after + 4, 1, 1_000.0, 0.5);
    assert!((reader.read().gain_db[3] + 2.0).abs() < 1e-3, "measured again once read");
}

#[test]
fn bypass_rest_respects_the_analyzer_and_scheduled_edits_and_allocates_nothing() {
    let (control, eq) = Eq::new(RATE, FRAMES);
    let mut eq = eq.with_sidechain().with_midi();
    let mut rig = Rig::new(&eq, &FORMAT);
    // The analyzer starts with a finite request to fill its history.
    for n in 0..512 {
        rig.run(&mut eq, &Block::new(n * u64::from(FRAMES), FRAMES, RATE));
    }
    assert!(architect::rt::assert_no_alloc(|| eq.skip_bypassed(true)));
    let at = 512 * u64::from(FRAMES);
    control
        .schedule(at + 128, eq::position(id::OUTPUT).unwrap(), Normalized::new(0.6))
        .unwrap();
    assert!(!eq.skip_bypassed(false));
    rig.run(&mut eq, &Block::new(at, FRAMES, RATE));
    assert!(architect::rt::assert_no_alloc(|| eq.skip_bypassed(true)));
    control.analyzer().tick(60.);
    assert!(!eq.skip_bypassed(false));
}

#[test]
fn processor_group_keeps_eq_history_on_return_to_single_tracks_and_allocates_nothing() {
    use processor::{BatchLane, Direction, Inputs, Outputs, PortBuffer};
    let make = || Eq::new(RATE, FRAMES);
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
    let mut hits = 0;
    for pass in 0..240 {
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
            if pass == 0 || pass == 201 {
                for c in [&scalar[k].0, &grouped[k].0] {
                    for (name, value) in [
                        (band(id::BAND_GAIN, k), if pass == 0 { 0.8 } else { 0.25 }),
                        (band(id::BAND_ON, k), 1.),
                    ] {
                        c.set(&ParameterId::name(&name), Normalized::new(value)).unwrap();
                    }
                }
            }
            scalar[k]
                .1
                .process(&block, &Inputs::new(&ins[k]), &mut Outputs::new(&mut expected[k]));
        }
        let [a, b] = &mut grouped;
        let [l, r] = &mut outs;
        let done = if pass < 235
            && let (Some(x), Some(y)) = (a.1.batch_state(), b.1.batch_state())
        {
            let mut lanes = [
                BatchLane {
                    state: x,
                    inputs: Inputs::new(&ins[0]),
                    outputs: Outputs::new(l),
                },
                BatchLane {
                    state: y,
                    inputs: Inputs::new(&ins[1]),
                    outputs: Outputs::new(r),
                },
            ];
            architect::rt::assert_no_alloc(|| (batch.run)(&block, &mut lanes))
        } else {
            false
        };
        if done {
            hits += 1;
        } else {
            for k in 0..2 {
                grouped[k].1.process(&block, &Inputs::new(&ins[k]), &mut Outputs::new(&mut outs[k]));
            }
        }
        for k in 0..2 {
            for ch in 0..2 {
                let x = outs[k][0].get::<Audio>().unwrap().channel(ch);
                let y = expected[k][0].get::<Audio>().unwrap().channel(ch);
                assert!(x.iter().zip(y).all(|(a, b)| a.to_bits() == b.to_bits()), "block {pass}");
            }
        }
    }
    assert!(hits > 0);
}

#[test]
fn processor_group_leaves_hardware_models_out_of_the_plan() {
    let mut values = Values::default();
    values.0[crate::MODEL] = 1.0;
    let (_, mut eq) = Eq::with_values(values, RATE, FRAMES);
    assert!(eq.batch().is_none());
    assert!(eq.batch_state().is_none());
}

#[test]
fn a_new_passage_forgets_auto_threshold_history_and_sampling_phase_and_allocates_nothing() {
    let dynamic = [
        (id::BAND_ON, 2, 1.0),
        (id::BAND_GAIN, 2, 3.0),
        (id::BAND_DYN_RANGE, 2, -9.0),
        (id::BAND_DYN_AUTO, 2, 1.0),
    ];
    let (_control, mut eq) = Eq::with_values(with(&dynamic), RATE, FRAMES);
    let mut rig = Rig::new(&eq, &FORMAT);
    let mut passage = |restart| {
        if restart {
            architect::rt::assert_no_alloc(|| eq.restart_dynamics(false));
        }
        let mut heard = Vec::new();
        for n in 0..101 {
            rig.clear_inputs(FRAMES);
            for ch in 0..2 {
                for (i, x) in rig.input::<Audio>(0).unwrap().channel_mut(ch).iter_mut().enumerate() {
                    *x = input(n * FRAMES as usize + i, ch);
                }
            }
            rig.run(&mut eq, &Block::new((n as u64) * u64::from(FRAMES), FRAMES, RATE));
            heard.extend_from_slice(rig.output::<Audio>(0).unwrap().channel(0));
        }
        heard
    };
    let fresh = passage(false);
    assert_ne!(fresh, passage(false));
    assert_eq!(fresh.iter().zip(passage(true)).position(|(a, b)| *a != b), None);
}
