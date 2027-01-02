//! `process`, called by hand: the modulation on the engine plays exactly
//! what modulation-dsp's chains play called directly, parameter and profile
//! changes included; its declared latency is what an impulse measures;
//! nothing is allocated on the audio thread while another thread changes
//! its parameters and profile; and a slot's list of values is the whole truth.

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
};

use crate::{Chains, Modulation, ModulationError, Values};
use audio::Audio;
use dsp_core::time::{Flavour, MusicalTime, NoteValue};
use modulation::id;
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

/// Bursts of a ramp and silence, different per side.
fn input(n: usize, channel: usize) -> f32 {
    if (n / 2_000) % 3 == 2 {
        0.0
    } else {
        (((n * 13 + channel * 7) % 97) as f32 / 97.0 - 0.5) * 0.5
    }
}

fn profile(name: &str) -> f64 {
    let at = modulation::profiles::profile_index(name).expect("a profile");
    at as f64 / (modulation::profiles::PROFILES.len() - 1) as f64
}

/// Run `blocks` blocks through the engine, setting `changes` (block,
/// parameter, normalized value) before their block.
fn through_the_engine(blocks: usize, changes: &[(usize, &str, f64)]) -> [Vec<f32>; 2] {
    let (controller, mut modulation) = Modulation::new(RATE, FRAMES);
    let mut rig = Rig::new(&modulation, &FORMAT);
    let mut out = [Vec::new(), Vec::new()];
    let mut block = Block::new(0, FRAMES, RATE);
    for n in 0..blocks {
        for (_, name, value) in changes.iter().filter(|(at, ..)| *at == n) {
            controller
                .set(&ParameterId::name(*name), Normalized::new(*value))
                .expect("a modulation parameter");
        }
        rig.clear_inputs(FRAMES);
        let sound = rig.input::<Audio>(0).expect("a sound in");
        for channel in 0..2 {
            for (k, sample) in sound.channel_mut(channel).iter_mut().enumerate() {
                *sample = input(n * FRAMES as usize + k, channel);
            }
        }
        rig.run(&mut modulation, &block);
        let played = rig.output::<Audio>(0).expect("a sound out");
        for (channel, out) in out.iter_mut().enumerate() {
            out.extend_from_slice(played.channel(channel));
        }
        block = block.next();
        controller.collect();
    }
    out
}

/// The same, through modulation-dsp's chains called directly: the profile
/// applied every block, the incoming chain reset on a switch, the output trim.
fn by_hand(blocks: usize, changes: &[(usize, &str, f64)]) -> [Vec<f32>; 2] {
    let mut values = Values::default();
    let mut chains = Chains::new(&values, RATE, FRAMES);
    let parameters = modulation::parameters();
    let mut out = [Vec::new(), Vec::new()];
    let mut trims = [dsp_core::Glide::new(f64::from(RATE.hz())); 2];
    for n in 0..blocks {
        for (_, name, value) in changes.iter().filter(|(at, ..)| *at == n) {
            let at = modulation::position(name).expect("a modulation parameter");
            values.0[at] = parameters[at].plain(Normalized::new(*value));
        }
        let profile = values.profile();
        let chain = profile.voicing.circuit.chain();
        if chain != chains.current {
            chains.current = chain;
            match chain {
                modulation::profiles::Chain::Delay => dsp_core::audio::Processor::reset(&mut chains.chorus),
                modulation::profiles::Chain::Tremolo => dsp_core::audio::Processor::reset(&mut chains.trem),
                modulation::profiles::Chain::Wah => dsp_core::audio::Processor::reset(&mut chains.wah),
                modulation::profiles::Chain::Phaser => dsp_core::audio::Processor::reset(&mut chains.phaser),
            }
        }
        modulation_dsp::profiles::apply(
            profile,
            &values.controls(),
            &mut chains.chorus,
            &mut chains.trem,
            &mut chains.wah,
            &mut chains.phaser,
        );
        let range = n * FRAMES as usize..(n + 1) * FRAMES as usize;
        let mut left: Vec<f64> = range.clone().map(|k| f64::from(input(k, 0))).collect();
        let mut right: Vec<f64> = range.map(|k| f64::from(input(k, 1))).collect();
        chains.play(&mut left, &mut right);
        let gain = f64::from(10.0_f32.powf(values.get(id::OUTPUT) as f32 / 20.0));
        out[0].extend(left.iter().map(|s| *s as f32 * trims[0].next(gain) as f32));
        out[1].extend(right.iter().map(|s| *s as f32 * trims[1].next(gain) as f32));
    }
    out
}

#[test]
fn the_places_it_reads_are_the_contracts() {
    for (at, name) in crate::places() {
        assert_eq!(modulation::position(name), Some(at), "{name}");
    }
}

#[test]
fn the_rate_reads_in_the_hertz_it_plays() {
    let rate = &modulation::parameters()[modulation::position(id::RATE).unwrap()];
    for knob in [0.0_f32, 0.2, 0.5, 0.81, 1.0] {
        let plays = f64::from(modulation_dsp::profiles::rate_hz_from(knob));
        let reads = rate.shown(f64::from(knob));
        assert!((reads - plays).abs() <= 1e-4 * plays, "{knob}: reads {reads}, plays {plays}");
    }
}

#[test]
fn a_synced_rates_note_values_are_dsp_cores() {
    for (note, name) in MusicalTime::ALL.iter().zip(parameters::NOTE_VALUES) {
        assert_eq!(note.label(), name);
    }
    assert_eq!(modulation::NOTE_VALUES as usize, MusicalTime::COUNT);
    assert_eq!(
        MusicalTime::from_index(modulation::DEFAULT_NOTE as usize),
        MusicalTime::new(NoteValue::Quarter, Flavour::Straight)
    );
}

#[test]
fn it_plays_what_modulation_dsp_plays_called_directly_through_parameter_and_profile_changes() {
    let changes = [
        (5, id::DEPTH, 0.9),
        (10, id::RATE, 0.8),
        (15, id::KNOB_B, 0.2),
        (20, id::PROFILE, profile("tape")),
        (25, id::OUTPUT, 0.3),
        (30, id::PROFILE, profile("flanger_bbd")),
        (35, id::KNOB_A, 0.9),
        (40, id::PROFILE, profile("trem_harmonic")),
        (45, id::KNOB_C, 0.1),
        (50, id::PROFILE, profile("wah_pattern")),
        (55, id::MIX, 0.7),
        (60, id::PROFILE, profile("wah_auto")),
        (65, id::PROFILE, profile("vibrato_ce1")),
        (70, id::RATE_SYNC, 1.0),
        (72, id::PROFILE, profile("trem_stereo")),
        // The added circuits stand in front of the list's.
        (75, id::ADDED, 1.0 / 15.0),
        (85, id::ADDED, 2.0 / 15.0),
        (90, id::KNOB_C, 0.9),
        (95, id::ADDED, 0.0),
    ];
    let engine = through_the_engine(100, &changes);
    let direct = by_hand(100, &changes);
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

#[test]
fn its_declared_latency_is_what_an_impulse_measures() {
    // A tremolo, no depth: the impulse comes out where the dry sound does.
    let (controller, mut modulation) = Modulation::new(RATE, FRAMES);
    controller
        .set(&ParameterId::name(id::PROFILE), Normalized::new(profile("trem_opto")))
        .unwrap();
    controller.set(&ParameterId::name(id::DEPTH), Normalized::new(0.0)).unwrap();
    let mut rig = Rig::new(&modulation, &FORMAT);
    let mut heard = Vec::new();
    let mut block = Block::new(0, FRAMES, RATE);
    for n in 0..4 {
        rig.clear_inputs(FRAMES);
        if n == 1 {
            for channel in 0..2 {
                rig.input::<Audio>(0).unwrap().channel_mut(channel)[100] = 1.0;
            }
        }
        rig.run(&mut modulation, &block);
        heard.extend_from_slice(rig.output::<Audio>(0).unwrap().channel(0));
        block = block.next();
    }
    let peak = heard
        .iter()
        .enumerate()
        .fold((0, 0.0_f32), |best, (k, s)| if s.abs() > best.1 { (k, s.abs()) } else { best });
    assert!(peak.1 > 0.1, "the impulse came out: {}", peak.1);
    assert_eq!(
        peak.0 as u32 - (FRAMES + 100),
        modulation.latency(),
        "the impulse lands {} frames late",
        peak.0 as i64 - i64::from(FRAMES + 100)
    );
    assert_eq!(modulation.latency(), 0);
}

#[test]
fn a_parameter_it_doesnt_have_is_refused_by_name_and_number() {
    let (controller, _) = Modulation::new(RATE, FRAMES);
    assert!(matches!(
        controller.set(&ParameterId::name("feedback"), Normalized::new(0.5)),
        Err(ModulationError::NoSuchParameter { .. })
    ));
    assert!(
        controller
            .set_index(modulation::PARAMETER_COUNT as u32, Normalized::new(0.5))
            .is_err()
    );
    controller
        .set_index(modulation::position(id::MIX).unwrap() as u32, Normalized::new(0.25))
        .unwrap();
    assert_eq!(controller.values().get(id::MIX), 0.25);
}

#[test]
fn a_slots_values_are_the_whole_truth_and_a_value_taken_off_goes_back_to_its_default() {
    let (controller, _) = Modulation::new(RATE, FRAMES);
    let (mix, depth) = (
        modulation::position(id::MIX).unwrap() as u32,
        modulation::position(id::DEPTH).unwrap() as u32,
    );
    controller
        .set_all([
            (mix, Normalized::new(1.0)),
            (depth, Normalized::new(0.9)),
            (9_999, Normalized::new(0.1)),
        ])
        .unwrap();
    assert_eq!((controller.values().get(id::MIX), controller.values().get(id::DEPTH)), (1.0, 0.9));
    controller.set_all([(depth, Normalized::new(0.9))]).unwrap();
    assert_eq!(controller.values().get(id::MIX), 0.5, "the contract's default mix");
}

#[test]
fn processing_allocates_nothing_while_another_thread_changes_its_parameters_and_profile() {
    let (controller, mut modulation) = Modulation::new(RATE, FRAMES);
    let done = Arc::new(AtomicBool::new(false));
    let turner = {
        let done = done.clone();
        thread::spawn(move || {
            let mut n = 0_u32;
            while !done.load(Ordering::Relaxed) {
                // Every parameter, the profile among them (stepping through
                // every profile, so every chorus engine is sent); one that
                // can't be sent yet waits for the next try.
                let index = n % modulation::PARAMETER_COUNT as u32;
                let value = if index == 0 {
                    f64::from(n / 11 % 22) / 21.0
                } else {
                    f64::from(n % 100) / 100.0
                };
                let _ = controller.set_index(index, Normalized::new(value));
                controller.collect();
                n += 1;
            }
            n
        })
    };
    let mut rig = Rig::new(&modulation, &FORMAT);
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
            rig.run(&mut modulation, &block);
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
/// thread allocates nothing in the blocks after (where the chorus would
/// build an engine, the controller has built it instead).
#[test]
fn no_parameter_of_any_profile_allocates_on_the_audio_thread() {
    let circuits: Vec<_> = modulation::profiles::circuits().collect();
    let mut allocated = Vec::new();
    #[expect(
        clippy::needless_range_loop,
        reason = "from is the profile's number, as well as what indexes the list"
    )]
    for from in 0..circuits.len() {
        for index in 0..modulation::PARAMETER_COUNT as u32 {
            for value in [0.0, 0.37, 1.0] {
                let mut values = Values::default();
                let (of_the_list, added) = modulation::profiles::picking(from);
                values.0[0] = of_the_list.unwrap_or(0.0);
                values.0[11] = added;
                let (controller, mut modulation) = Modulation::with_values(values, RATE, FRAMES);
                let mut rig = Rig::new(&modulation, &FORMAT);
                let mut block = Block::new(0, FRAMES, RATE);
                rig.clear_inputs(FRAMES);
                rig.run(&mut modulation, &block);
                block = block.next();
                controller.set_index(index, Normalized::new(value)).expect("a modulation parameter");
                let ((), calls) = architect::rt::allocator_calls(|| {
                    for _ in 0..3 {
                        rig.clear_inputs(FRAMES);
                        rig.run(&mut modulation, &block);
                        block = block.next();
                    }
                });
                if calls > 0 {
                    allocated.push(format!(
                        "{} {:?} = {value}: {calls}",
                        circuits[from].id,
                        modulation::parameters()[index as usize].id
                    ));
                }
            }
        }
    }
    assert!(allocated.is_empty(), "{}", allocated.join("\n"));
}
