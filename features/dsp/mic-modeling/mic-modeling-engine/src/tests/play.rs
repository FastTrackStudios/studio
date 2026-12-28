//! `process`, called by hand: the mic modeller on the engine plays exactly
//! what `mic-modeling-dsp`'s mics play called directly, through parameter
//! changes and changes of model, dual and 180 included; its declared
//! latency is what an impulse measures; nothing is allocated on the audio
//! thread while another thread changes its parameters; and a slot's list
//! of values is the whole truth.

use super::common;

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
};

use crate::{Mic, MicError, Values};
use audio::Audio;
use mic_modeling::id;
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

/// Bursts of a ramp and silence, different per capsule.
fn input(n: usize, channel: usize) -> f32 {
    if (n / 2_000) % 3 == 2 {
        0.0
    } else {
        (((n * 13 + channel * 7) % 97) as f32 / 97.0 - 0.5) * 0.5
    }
}

/// A choice's position for index `at` of `count`.
fn choice(at: usize, count: usize) -> f64 {
    at as f64 / (count - 1) as f64
}

/// Run `blocks` blocks through the engine, setting `changes` (block,
/// parameter, normalized value) before their block.
fn through_the_engine(blocks: usize, changes: &[(usize, &str, f64)]) -> [Vec<f32>; 2] {
    let (controller, mut mic) = Mic::new(RATE, common::models()).expect("the default mic");
    let mut rig = Rig::new(&mic, &FORMAT);
    let mut out = [Vec::new(), Vec::new()];
    let mut block = Block::new(0, FRAMES, RATE);
    for n in 0..blocks {
        for (_, name, value) in changes.iter().filter(|(at, ..)| *at == n) {
            controller
                .set(&ParameterId::name(*name), Normalized::new(*value))
                .expect("a mic parameter");
        }
        rig.clear_inputs(FRAMES);
        let sound = rig.input::<Audio>(0).expect("a sound in");
        for channel in 0..2 {
            for (k, sample) in sound.channel_mut(channel).iter_mut().enumerate() {
                *sample = input(n * FRAMES as usize + k, channel);
            }
        }
        rig.run(&mut mic, &block);
        let played = rig.output::<Audio>(0).expect("a sound out");
        for (channel, out) in out.iter_mut().enumerate() {
            out.extend_from_slice(played.channel(channel));
        }
        block = block.next();
        controller.collect();
    }
    out
}

/// The same, through the DSP's mics called directly: new mics where the
/// models change, the values written in where anything else does.
fn by_hand(blocks: usize, changes: &[(usize, &str, f64)]) -> [Vec<f32>; 2] {
    let models = common::models();
    let mut values = Values::default();
    let mut mics = crate::mics(&values, RATE, &models).expect("the default mic");
    let parameters = mic_modeling::parameters();
    let mut out = [Vec::new(), Vec::new()];
    for n in 0..blocks {
        let before = values;
        for (_, name, value) in changes.iter().filter(|(at, ..)| *at == n) {
            let at = mic_modeling::position(name).expect("a mic parameter");
            values.0[at] = parameters[at].plain(Normalized::new(*value));
        }
        if values.want() != before.want() {
            mics = crate::mics(&values, RATE, &models).expect("a mic");
        } else if values != before {
            mics.sync(&values);
        }
        for k in n * FRAMES as usize..(n + 1) * FRAMES as usize {
            let (left, right) = mics.process(f64::from(input(k, 0)), f64::from(input(k, 1)));
            out[0].push(left as f32);
            out[1].push(right as f32);
        }
    }
    out
}

#[test]
fn the_places_it_reads_are_the_contracts() {
    for (at, name) in crate::places() {
        assert_eq!(mic_modeling::position(name), Some(at), "{name}");
    }
    assert_eq!(crate::places().len(), mic_modeling::PARAMETER_COUNT);
}

#[test]
fn it_plays_what_the_dsp_plays_called_directly_through_parameter_and_model_changes() {
    let changes = [
        (4, id::PATTERN_1, choice(2, 9)),
        (6, id::AXIS_1, 0.3),
        (8, id::PROXIMITY, 0.8),
        (10, id::TYPE_1, choice(5, 40)),
        (12, id::FILTER_1, choice(2, 4)),
        (14, id::DUAL, 1.0),
        (16, id::MIX, 0.4),
        (18, id::ALIGN, 0.7),
        (20, id::TYPE_2, choice(9, 40)),
        (22, id::SOLO, choice(2, 3)),
        (24, id::SOLO, 0.0),
        (26, id::OUTPUT, 0.3),
        (28, id::REAR_TRIM, 0.6),
        (30, id::SOURCE, 1.0),
        (32, id::STEREO_180, 1.0),
        (34, id::PAN, 0.3),
        (36, id::WIDTH, 0.8),
        (38, id::LINK, 0.0),
        (40, id::PATTERN_2, choice(7, 9)),
        (42, id::PHASE, 1.0),
        (44, id::SWAP, 1.0),
    ];
    let engine = through_the_engine(50, &changes);
    let direct = by_hand(50, &changes);
    assert!(engine[0].iter().any(|s| s.abs() > 1e-3), "it played");
    assert!(
        engine[0].iter().zip(&engine[1]).any(|(l, r)| l != r),
        "the 180 pair plays two sides"
    );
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
fn its_declared_latency_is_what_an_impulse_measures() {
    // An impulse on the front capsule: the pressure kernel's pulse sits at
    // the look-ahead, its gradient's 3 frames later and smaller.
    let (_, mut mic) = Mic::new(RATE, common::models()).unwrap();
    let mut rig = Rig::new(&mic, &FORMAT);
    let mut heard = Vec::new();
    let mut block = Block::new(0, FRAMES, RATE);
    for n in 0..3 {
        rig.clear_inputs(FRAMES);
        if n == 1 {
            rig.input::<Audio>(0).unwrap().channel_mut(0)[100] = 1.0;
        }
        rig.run(&mut mic, &block);
        heard.extend_from_slice(rig.output::<Audio>(0).unwrap().channel(0));
        block = block.next();
    }
    let peak = heard
        .iter()
        .enumerate()
        .fold((0, 0.0_f32), |best, (k, s)| if s.abs() > best.1 { (k, s.abs()) } else { best });
    assert_eq!(peak.0 as u32 - (FRAMES + 100), mic.latency());
    assert_eq!(mic.latency(), 24, "half a millisecond at 48 kHz");
}

#[test]
fn with_no_model_there_is_no_mic_and_a_missing_one_plays_as_the_default() {
    assert!(matches!(Mic::new(RATE, common::none()), Err(MicError::NoModel { .. })));
    assert!(matches!(
        Mic::new(SampleRate::constant(22_050), common::models()),
        Err(MicError::NoModel { rate: 22_050, .. })
    ));
    let only_the_default: crate::Models =
        Arc::new(|wanted: crate::Wanted| (wanted.mic == mic_modeling::DEFAULT_MIC).then(|| common::model(None, 1.0).expect("a model")));
    let (controller, _) = Mic::new(RATE, only_the_default).unwrap();
    controller
        .set(&ParameterId::name(id::TYPE_1), Normalized::new(choice(5, 40)))
        .expect("the default stands in");
    assert_eq!(controller.values().get(id::TYPE_1), 5.0);
}

#[test]
fn a_parameter_it_doesnt_have_is_refused_by_name_and_number() {
    let (controller, _) = Mic::new(RATE, common::models()).unwrap();
    assert!(matches!(
        controller.set(&ParameterId::name("shimmer"), Normalized::new(0.5)),
        Err(MicError::NoSuchParameter { .. })
    ));
    assert!(
        controller
            .set_index(mic_modeling::PARAMETER_COUNT as u32, Normalized::new(0.5))
            .is_err()
    );
    controller
        .set_index(mic_modeling::position(id::OUTPUT).unwrap() as u32, Normalized::new(0.75))
        .unwrap();
    assert_eq!(controller.values().get(id::OUTPUT), 6.0);
}

#[test]
fn a_slots_values_are_the_whole_truth_and_a_value_taken_off_goes_back_to_its_default() {
    let (controller, _) = Mic::new(RATE, common::models()).unwrap();
    let (width, mix) = (
        mic_modeling::position(id::WIDTH).unwrap() as u32,
        mic_modeling::position(id::MIX).unwrap() as u32,
    );
    controller
        .set_all([
            (width, Normalized::new(0.0)),
            (mix, Normalized::new(1.0)),
            (9_999, Normalized::new(0.1)),
        ])
        .unwrap();
    assert_eq!((controller.values().get(id::WIDTH), controller.values().get(id::MIX)), (0.0, 1.0));
    controller.set_all([(mix, Normalized::new(1.0))]).unwrap();
    assert_eq!(controller.values().get(id::WIDTH), 1.0, "the contract's default width");
}

#[test]
fn processing_allocates_nothing_while_another_thread_changes_its_parameters_and_models() {
    let (controller, mut mic) = Mic::new(RATE, common::models()).unwrap();
    let done = Arc::new(AtomicBool::new(false));
    let turner = {
        let done = done.clone();
        thread::spawn(move || {
            let mut n = 0_u32;
            while !done.load(Ordering::Relaxed) {
                let value = Normalized::new(f64::from(n % 100) / 100.0);
                // Every parameter, the models among them; new mics that can't
                // be sent yet wait for the next try.
                let _ = controller.set_index(n % mic_modeling::PARAMETER_COUNT as u32, value);
                controller.collect();
                n += 1;
            }
            n
        })
    };
    let mut rig = Rig::new(&mic, &FORMAT);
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
            rig.run(&mut mic, &block);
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

/// In each mode (one mic, dual, 180), every parameter set to three values:
/// the audio thread allocates nothing in the blocks after (where other
/// models are wanted, the controller has made the mics instead).
#[test]
fn no_parameter_in_any_mode_allocates_on_the_audio_thread() {
    let mut allocated = Vec::new();
    for mode in [None, Some(id::DUAL), Some(id::STEREO_180)] {
        for index in 0..mic_modeling::PARAMETER_COUNT as u32 {
            for value in [0.0, 0.37, 1.0] {
                let mut values = Values::default();
                if let Some(mode) = mode {
                    values.0[mic_modeling::position(mode).unwrap()] = 1.0;
                }
                let (controller, mut mic) = Mic::with_values(values, RATE, common::models()).unwrap();
                let mut rig = Rig::new(&mic, &FORMAT);
                let mut block = Block::new(0, FRAMES, RATE);
                rig.clear_inputs(FRAMES);
                rig.run(&mut mic, &block);
                block = block.next();
                controller.set_index(index, Normalized::new(value)).expect("a mic parameter");
                let ((), calls) = architect::rt::allocator_calls(|| {
                    for _ in 0..3 {
                        rig.clear_inputs(FRAMES);
                        rig.run(&mut mic, &block);
                        block = block.next();
                    }
                });
                if calls > 0 {
                    allocated.push(format!(
                        "{mode:?} {:?} = {value}: {calls}",
                        mic_modeling::parameters()[index as usize].id
                    ));
                }
            }
        }
    }
    assert!(allocated.is_empty(), "{}", allocated.join("\n"));
}

#[test]
fn one_insert_at_playback_and_export_sizes_plays_the_same_samples() {
    fn play(slot: &str, sizes: &[u32]) -> [Vec<u32>; 2] {
        let (controller, mut mic) = Mic::insert(RATE, common::models(), slot).unwrap();
        let mut rig = Rig::new(
            &mic,
            &Format {
                max_frames: 1024,
                ..FORMAT
            },
        );
        let mut out = [Vec::new(), Vec::new()];
        let mut at = 0;
        let mut blocks = sizes.iter().cycle();
        for (end, name, value) in [
            (6_115, id::PATTERN_1, choice(2, 9)),
            (14_025, id::TYPE_1, choice(5, 40)),
            (21_714, id::DUAL, 1.0),
            (64_000, id::MIX, 0.4),
        ] {
            controller.set(&ParameterId::name(name), Normalized::new(value)).unwrap();
            while at < end {
                let n = (*blocks.next().unwrap()).min(end - at);
                rig.clear_inputs(n);
                let sound = rig.input::<Audio>(0).unwrap();
                for channel in 0..2 {
                    for (i, x) in sound.channel_mut(channel).iter_mut().take(n as usize).enumerate() {
                        *x = input(at as usize + i, channel);
                    }
                }
                rig.run(&mut mic, &Block::new(u64::from(at), n, RATE));
                let played = rig.output::<Audio>(0).unwrap();
                for (channel, data) in out.iter_mut().enumerate() {
                    data.extend(played.channel(channel).iter().take(n as usize).map(|s| s.to_bits()));
                }
                controller.collect();
                at += n;
            }
        }
        out
    }
    let export = play("5031", &[1024]);
    assert!(export[0].iter().any(|&bits| f32::from_bits(bits).abs() > 0.01));
    // Copying the insert or duplicating its track assigns a fresh block ID.
    for duplicate in ["5032", "5052", "track-copy-1"] {
        let copy = play(duplicate, &[32]);
        for (a, b) in copy.iter().zip(&export) {
            assert_eq!(a.len(), b.len());
            assert_eq!(a.iter().zip(b).position(|(x, y)| x != y), None, "copy {duplicate}");
        }
    }
    for sizes in [&[16][..], &[32], &[64], &[128], &[256], &[512], &[17, 32, 511, 1024, 127]] {
        let playback = play("5031", sizes);
        for (channel, (a, b)) in playback.iter().zip(&export).enumerate() {
            assert_eq!(a.len(), b.len());
            assert_eq!(a.iter().zip(b).position(|(x, y)| x != y), None, "{sizes:?}, channel {channel}");
        }
    }
}
