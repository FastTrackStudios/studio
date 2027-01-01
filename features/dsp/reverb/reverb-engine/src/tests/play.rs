//! `process`, called by hand: the reverb on the engine plays exactly what
//! reverb-dsp's chain plays called directly, parameter and profile changes
//! included; its declared latency is what an impulse measures; nothing is
//! allocated on the audio thread while another thread changes its
//! parameters and profile; and a slot's list of values is the whole truth.

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
};

use crate::{Reverb, ReverbError, Values};
use audio::Audio;
use dsp_core::audio::Processor as _;
use parameters::{Normalized, ParameterId};
use processor::{Format, Processor, Rig};
use reverb::id;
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
    let at = reverb::profiles::profile_index(name).expect("a profile");
    at as f64 / (reverb::profiles::PROFILES.len() - 1) as f64
}

/// Run `blocks` blocks through the engine's reverb, setting `changes`
/// (block, parameter, normalized value) before their block.
fn through_the_engine(blocks: usize, changes: &[(usize, &str, f64)]) -> [Vec<f32>; 2] {
    let (controller, mut reverb) = Reverb::new(RATE, FRAMES);
    let mut rig = Rig::new(&reverb, &FORMAT);
    let mut out = [Vec::new(), Vec::new()];
    let mut block = Block::new(0, FRAMES, RATE);
    for n in 0..blocks {
        for (_, name, value) in changes.iter().filter(|(at, ..)| *at == n) {
            controller
                .set(&ParameterId::name(*name), Normalized::new(*value))
                .expect("a reverb parameter");
        }
        rig.clear_inputs(FRAMES);
        let sound = rig.input::<Audio>(0).expect("a sound in");
        for channel in 0..2 {
            for (k, sample) in sound.channel_mut(channel).iter_mut().enumerate() {
                *sample = input(n * FRAMES as usize + k, channel);
            }
        }
        rig.run(&mut reverb, &block);
        let played = rig.output::<Audio>(0).expect("a sound out");
        for (channel, out) in out.iter_mut().enumerate() {
            out.extend_from_slice(played.channel(channel));
        }
        block = block.next();
        controller.collect();
    }
    out
}

/// What still rings in `chain`, fading over a block.
fn ring_out(chain: &mut crate::ReverbChain) -> [Vec<f32>; 2] {
    let frames = FRAMES as usize;
    let mut tail = [vec![0.0; frames], vec![0.0; frames]];
    let [left, right] = &mut tail;
    chain.process(left, right);
    tail.map(|side| {
        let faded = side.iter().enumerate();
        faded.map(|(n, s)| (s * (1.0 - (n + 1) as f64 / frames as f64)) as f32).collect()
    })
}

/// The same, through reverb-dsp's chain called directly: a new chain where
/// the profile changes, the values written in where anything changes.
fn by_hand(blocks: usize, changes: &[(usize, &str, f64)]) -> [Vec<f32>; 2] {
    let mut values = Values::default();
    let mut chain = crate::chain(&values, RATE, FRAMES);
    let parameters = reverb::parameters();
    let mut out = [Vec::new(), Vec::new()];
    for n in 0..blocks {
        let before = values;
        for (_, name, value) in changes.iter().filter(|(at, ..)| *at == n) {
            let at = reverb::position(name).expect("a reverb parameter");
            values.0[at] = parameters[at].plain(Normalized::new(*value));
        }
        let mut was = None;
        if crate::rebuilds(&before, &values) {
            was = Some(std::mem::replace(&mut chain, crate::chain(&values, RATE, FRAMES)));
        }
        if values != before {
            crate::sync(&mut chain, &values);
        }
        let range = n * FRAMES as usize..(n + 1) * FRAMES as usize;
        let mut left: Vec<f64> = range.clone().map(|k| f64::from(input(k, 0))).collect();
        let mut right: Vec<f64> = range.map(|k| f64::from(input(k, 1))).collect();
        chain.process(&mut left, &mut right);
        out[0].extend(left.iter().map(|s| *s as f32));
        out[1].extend(right.iter().map(|s| *s as f32));
        if let Some(mut was) = was {
            // The one replaced rings out under it, over the block.
            for (heard, tail) in out.iter_mut().zip(ring_out(&mut was)) {
                let from = heard.len() - tail.len();
                heard[from..].iter_mut().zip(tail).for_each(|(sample, tail)| *sample += tail);
            }
        }
    }
    out
}

#[test]
fn the_places_it_reads_are_the_contracts() {
    for (at, name) in crate::places() {
        assert_eq!(reverb::position(name), Some(at), "{name}");
    }
}

#[test]
fn it_plays_what_reverb_dsp_plays_called_directly_through_parameter_and_profile_changes() {
    let changes = [
        (10, id::MIX, 0.8),
        (20, id::DECAY, 0.9),
        (25, &*reverb::band_id(id::POST_GAIN, 2), 0.8),
        (30, id::PREDELAY, 0.05),
        (40, id::PROFILE, profile("plate_classic")),
        (50, id::SIZE, 0.2),
        (60, id::PROFILE, profile("room_medium")),
        (62, id::SIZE, 0.7),
        (65, id::DECAY_MODE, 0.5),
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

/// The changes that used to build a new chain, now made in place on the
/// audio thread (size on the halls, rooms and Random; everything on
/// Reflections), and the convolution's size and decay, which still do.
#[test]
fn it_plays_what_reverb_dsp_plays_through_size_decay_and_reflections_changes() {
    let changes = [
        (5, id::SIZE, 0.9),
        (10, id::DECAY, 0.2),
        (15, id::PROFILE, profile("ir")),
        (20, id::SIZE, 0.1),
        (25, id::DECAY, 1.0),
        (30, id::SIZE, 1.0),
        (35, id::PROFILE, profile("reflections")),
        (40, id::SIZE, 0.8),
        (42, id::DAMPING, 0.2),
        (44, id::CHARACTER_A, 0.9),
        (50, id::PROFILE, profile("random")),
        (55, id::SIZE, 0.0),
        (60, id::PROFILE, profile("hall_arena")),
        (62, id::SIZE, 1.0),
        (65, id::PROFILE, profile("room_chamber")),
        (67, id::SIZE, 0.3),
        (70, id::PROFILE, profile("hall_cathedral")),
        (72, id::SIZE, 0.6),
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

#[test]
fn its_declared_latency_is_what_an_impulse_measures() {
    // All dry: the impulse comes out where the reverb puts the dry sound.
    let (controller, mut reverb) = Reverb::new(RATE, FRAMES);
    controller.set(&ParameterId::name(id::MIX), Normalized::new(0.0)).unwrap();
    let mut rig = Rig::new(&reverb, &FORMAT);
    let mut heard = Vec::new();
    let mut block = Block::new(0, FRAMES, RATE);
    for n in 0..4 {
        rig.clear_inputs(FRAMES);
        if n == 1 {
            for channel in 0..2 {
                rig.input::<Audio>(0).unwrap().channel_mut(channel)[100] = 1.0;
            }
        }
        rig.run(&mut reverb, &block);
        heard.extend_from_slice(rig.output::<Audio>(0).unwrap().channel(0));
        block = block.next();
    }
    let peak = heard
        .iter()
        .enumerate()
        .fold((0, 0.0_f32), |best, (k, s)| if s.abs() > best.1 { (k, s.abs()) } else { best });
    assert_eq!(
        peak.0 as u32 - (FRAMES + 100),
        reverb.latency(),
        "the impulse lands {} frames late",
        peak.0 as i64 - i64::from(FRAMES + 100)
    );
    assert_eq!(reverb.latency(), 0);
}

#[test]
fn a_parameter_it_doesnt_have_is_refused_by_name_and_number() {
    let (controller, _) = Reverb::new(RATE, FRAMES);
    assert!(matches!(
        controller.set(&ParameterId::name("shimmer"), Normalized::new(0.5)),
        Err(ReverbError::NoSuchParameter { .. })
    ));
    assert!(controller.set_index(reverb::PARAMETER_COUNT as u32, Normalized::new(0.5)).is_err());
    controller
        .set_index(reverb::position(id::MIX).unwrap() as u32, Normalized::new(0.25))
        .unwrap();
    assert_eq!(controller.values().get(id::MIX), 0.25);
}

#[test]
fn a_slots_values_are_the_whole_truth_and_a_value_taken_off_goes_back_to_its_default() {
    let (controller, _) = Reverb::new(RATE, FRAMES);
    let (mix, decay) = (
        reverb::position(id::MIX).unwrap() as u32,
        reverb::position(id::DECAY).unwrap() as u32,
    );
    controller
        .set_all([
            (mix, Normalized::new(1.0)),
            (decay, Normalized::new(0.9)),
            (9_999, Normalized::new(0.1)),
        ])
        .unwrap();
    assert_eq!((controller.values().get(id::MIX), controller.values().get(id::DECAY)), (1.0, 0.9));
    controller.set_all([(decay, Normalized::new(0.9))]).unwrap();
    assert_eq!(controller.values().get(id::MIX), 0.5, "the contract's default mix");
}

#[test]
fn processing_allocates_nothing_while_another_thread_changes_its_parameters_and_profile() {
    let (controller, mut reverb) = Reverb::new(RATE, FRAMES);
    let done = Arc::new(AtomicBool::new(false));
    let turner = {
        let done = done.clone();
        thread::spawn(move || {
            let mut n = 0_u32;
            while !done.load(Ordering::Relaxed) {
                let value = Normalized::new(f64::from(n % 100) / 100.0);
                // Every parameter, the profile among them; a profile change
                // that can't be sent yet waits for the next try.
                let _ = controller.set_index(n % reverb::PARAMETER_COUNT as u32, value);
                controller.collect();
                n += 1;
            }
            n
        })
    };
    let mut rig = Rig::new(&reverb, &FORMAT);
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
            rig.run(&mut reverb, &block);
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
/// thread allocates nothing in the blocks after (a size, a decay, a
/// Reflections setting change the chain in place).
#[test]
fn no_parameter_of_any_profile_allocates_on_the_audio_thread() {
    let mut allocated = Vec::new();
    for profile in 0..reverb::profiles::PROFILES.len() {
        for index in 1..reverb::PARAMETER_COUNT as u32 {
            for value in [0.0, 0.37, 1.0] {
                let mut values = Values::default();
                values.0[0] = profile as f64;
                let (controller, mut reverb) = Reverb::with_values(values, RATE, FRAMES);
                let mut rig = Rig::new(&reverb, &FORMAT);
                let mut block = Block::new(0, FRAMES, RATE);
                rig.clear_inputs(FRAMES);
                rig.run(&mut reverb, &block);
                block = block.next();
                controller.set_index(index, Normalized::new(value)).expect("a reverb parameter");
                let ((), calls) = architect::rt::allocator_calls(|| {
                    for _ in 0..3 {
                        rig.clear_inputs(FRAMES);
                        rig.run(&mut reverb, &block);
                        block = block.next();
                    }
                });
                if calls > 0 {
                    allocated.push(format!(
                        "{} {:?} = {value}: {calls}",
                        reverb::profiles::PROFILES[profile].id,
                        reverb::parameters()[index as usize].id
                    ));
                }
            }
        }
    }
    assert!(allocated.is_empty(), "{}", allocated.join("\n"));
}

/// Every profile, every parameter but the profile changing every block
/// while it plays: the audio thread allocates and frees nothing. A size,
/// a Reflections setting are made in place there; the convolution's size
/// and decay arrive as a chain the controller built.
#[test]
fn sweeping_every_parameter_of_every_profile_while_it_plays_allocates_nothing() {
    let blocks = 24;
    for profile in 0..reverb::profiles::PROFILES.len() {
        let mut values = Values::default();
        values.0[0] = profile as f64;
        let (controller, mut reverb) = Reverb::with_values(values, RATE, FRAMES);
        let mut rig = Rig::new(&reverb, &FORMAT);
        let mut block = Block::new(0, FRAMES, RATE);
        let mut calls = 0;
        for n in 0..blocks {
            // Every parameter to a new value each block, from the control
            // side, the profile kept.
            let profile = Normalized::new(profile as f64 / (reverb::profiles::PROFILES.len() - 1) as f64);
            let sweep = (1..reverb::PARAMETER_COUNT as u32)
                .map(|index| (index, Normalized::new(((n * 37 + index as usize * 11) % 101) as f64 / 100.0)));
            controller
                .set_all(std::iter::once((0, profile)).chain(sweep))
                .expect("room for a new chain");
            rig.clear_inputs(FRAMES);
            if let Some(sound) = rig.input::<Audio>(0) {
                for channel in 0..2 {
                    for (k, sample) in sound.channel_mut(channel).iter_mut().enumerate() {
                        *sample = input(n * FRAMES as usize + k, channel);
                    }
                }
            }
            calls += architect::rt::allocator_calls(|| rig.run(&mut reverb, &block)).1;
            block = block.next();
            controller.collect();
        }
        assert_eq!(
            calls,
            0,
            "{}: the audio thread called the allocator {calls} time(s)",
            reverb::profiles::PROFILES[profile].id
        );
    }
}

/// A panel's spectra keep coming when a new profile's chain replaces the
/// playing one, and looking at them costs the audio thread no allocation.
#[test]
fn its_spectra_survive_a_new_profile_and_are_taken_without_allocating() {
    let (controller, mut reverb) = Reverb::new(RATE, FRAMES);
    let spectra = controller.spectra();
    let mut rig = Rig::new(&reverb, &FORMAT);
    let mut block = Block::new(0, FRAMES, RATE);
    let seconds = f64::from(FRAMES) / f64::from(RATE.hz());
    for name in ["hall_concert", "plate_classic", "room_medium"] {
        controller
            .set(&ParameterId::name(id::PROFILE), Normalized::new(profile(name)))
            .expect("room for a new chain");
        // Long enough for the last profile's bars to have fallen.
        let mut frame = spectra.read(seconds);
        for n in 0..600 {
            rig.clear_inputs(FRAMES);
            if let Some(sound) = rig.input::<Audio>(0) {
                for channel in 0..2 {
                    for (k, sample) in sound.channel_mut(channel).iter_mut().enumerate() {
                        *sample = input(n * FRAMES as usize + k, channel);
                    }
                }
            }
            let ((), calls) = architect::rt::allocator_calls(|| rig.run(&mut reverb, &block));
            assert_eq!(calls, 0, "{name}: the audio thread allocated");
            block = block.next();
            frame = spectra.read(seconds);
        }
        controller.collect();
        let peak = |bins: &[f32]| bins.iter().fold(f32::MIN, |p, b| p.max(*b));
        for (what, bins) in [("input", &frame.input), ("wet", &frame.wet), ("output", &frame.output)] {
            assert!(peak(bins) > -60.0, "{name}: the {what} spectrum is empty ({} dB)", peak(bins));
        }
    }
}

/// The level of the reverb alone is what rings on when the sound that went
/// in is over, and silence once nothing plays.
#[test]
fn the_reverbs_own_level_is_heard_after_the_sound_and_falls_in_silence() {
    let (controller, reverb) = Reverb::new(RATE, FRAMES);
    let mut rig = Rig::new(&reverb, &FORMAT);
    let mut reverb = reverb;
    let level = || {
        let feeds = controller.feeds(0.02);
        feeds.into_iter().find(|(name, _)| name == "wet").expect("a feed").1
    };
    assert_eq!(level(), [-120.0, -120.0]);
    let mut block = Block::new(0, 128, RATE);
    for i in 0..40 {
        rig.clear_inputs(128);
        // A click, and nothing after it.
        if i == 0 {
            for c in 0..2 {
                rig.input::<Audio>(0).unwrap().channel_mut(c)[0] = 1.0;
            }
        }
        rig.run(&mut reverb, &block);
        block = block.next();
    }
    let rings = level();
    assert!(rings.iter().all(|db| (-80.0..0.0).contains(db)), "{rings:?}");
    assert_eq!(level(), rings, "between blocks it holds");
    for _ in 0..20 {
        let _ = level();
    }
    assert_eq!(level(), [-120.0, -120.0], "nothing plays any more");
}

/// What a panel is handed, by its feeds' names: each at its length, and a
/// tail that holds at the top of the scale.
#[test]
fn its_feeds_are_the_spectra_and_the_tail_and_a_held_tail_is_finite() {
    let (controller, _reverb) = Reverb::new(RATE, FRAMES);
    let sizes = [
        ("spectrum", 128),
        ("spectrum_input", 128),
        ("spectrum_wet", 128),
        ("wet", 2),
        ("tail_span", 2),
        ("tail_plain", 128),
        ("tail_curve", 128),
        ("tail_seconds", 1),
    ];
    let settled = || {
        let _ = controller.feeds(0.02);
        controller.tails.lock().clone().wait();
        controller.tails_without_bands.lock().clone().wait();
        controller.feeds(0.02)
    };
    let of = |name: &str| settled().into_iter().find(|(id, _)| id == name).expect("a feed").1;
    assert_eq!(
        settled().iter().map(|(id, values)| (id.as_str(), values.len())).collect::<Vec<_>>(),
        sizes
    );
    let rings = of("tail_seconds")[0];
    assert!(rings > 0.05 && rings < 60.0, "{rings} s");

    controller
        .set(&ParameterId::name(id::FREEZE), Normalized::new(1.0))
        .expect("a switch");
    assert!(f64::from(controller.tail().overall) > crate::LONGEST_TAIL_S, "it holds");
    assert_eq!(of("tail_seconds"), [crate::LONGEST_TAIL_S]);
    assert!(of("tail_curve").iter().all(|s| s.is_finite() && *s <= crate::LONGEST_TAIL_S));
}

#[test]
fn a_new_play_repeats_the_opening_but_a_rolling_locate_keeps_the_tail_and_allocates_nothing() {
    let (_control, mut effect) = Reverb::new(RATE, FRAMES);

    let mut rig = Rig::new(&effect, &FORMAT);
    let mut block = Block::new(0, 128, RATE);
    let mut run = |rolling: bool| {
        let mut samples = Vec::new();
        for i in 0..101 {
            rig.clear_inputs(128);
            for c in 0..2 {
                for k in 0..128 {
                    rig.input::<Audio>(0).unwrap().channel_mut(c)[k] = input(i * 128 + k, c);
                }
            }
            architect::rt::assert_no_alloc(|| {
                if rolling && i == 39 {
                    effect.restart_dynamics(true);
                }
                rig.run(&mut effect, &block);
            });
            samples.extend_from_slice(&rig.output::<Audio>(0).unwrap().channel(0)[..128]);
            block = block.next();
        }
        architect::rt::assert_no_alloc(|| effect.restart_dynamics(false));
        samples
    };
    let opening = run(false);
    assert!(opening.iter().any(|&x| x != 0.));
    assert_eq!(opening, run(true));
}
