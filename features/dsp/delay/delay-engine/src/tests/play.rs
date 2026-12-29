//! `process`, called by hand: the delay on the engine plays exactly what
//! delay-dsp's chain plays called directly, parameter and profile changes
//! included; its declared latency is what an impulse measures; nothing is
//! allocated on the audio thread while another thread changes its
//! parameters and profile; and a slot's list of values is the whole truth.

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU32, Ordering},
    },
    thread,
};

use crate::{Delay, DelayError, Values};
use audio::Audio;
use delay::id;
use dsp_core::audio::Processor as _;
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
    let at = delay::profiles::profile_index(name).expect("a profile");
    at as f64 / (delay::profiles::PROFILES.len() - 1) as f64
}

/// Run `blocks` blocks through the engine's delay, setting `changes`
/// (block, parameter, normalized value) before their block.
fn through_the_engine(blocks: usize, changes: &[(usize, &str, f64)]) -> [Vec<f32>; 2] {
    let (controller, mut delay) = Delay::new(RATE, FRAMES);
    let mut rig = Rig::new(&delay, &FORMAT);
    let mut out = [Vec::new(), Vec::new()];
    let mut block = Block::new(0, FRAMES, RATE);
    for n in 0..blocks {
        for (_, name, value) in changes.iter().filter(|(at, ..)| *at == n) {
            controller
                .set(&ParameterId::name(*name), Normalized::new(*value))
                .expect("a delay parameter");
        }
        rig.clear_inputs(FRAMES);
        let sound = rig.input::<Audio>(0).expect("a sound in");
        for channel in 0..2 {
            for (k, sample) in sound.channel_mut(channel).iter_mut().enumerate() {
                *sample = input(n * FRAMES as usize + k, channel);
            }
        }
        rig.run(&mut delay, &block);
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
fn ring_out(chain: &mut crate::DelayChain) -> [Vec<f32>; 2] {
    let frames = FRAMES as usize;
    let mut tail = [vec![0.0; frames], vec![0.0; frames]];
    let [left, right] = &mut tail;
    chain.process(left, right);
    tail.map(|side| {
        let faded = side.iter().enumerate();
        faded.map(|(n, s)| (s * (1.0 - (n + 1) as f64 / frames as f64)) as f32).collect()
    })
}

/// The same, through delay-dsp's chain called directly: a new chain where
/// the profile changes, the values written in where anything changes.
fn by_hand(blocks: usize, changes: &[(usize, &str, f64)]) -> [Vec<f32>; 2] {
    let config = crate::config(RATE, FRAMES);
    let mut values = Values::default();
    let mut chain = crate::chain(&values, config);
    let parameters = delay::parameters();
    let mut out = [Vec::new(), Vec::new()];
    for n in 0..blocks {
        let before = values;
        for (_, name, value) in changes.iter().filter(|(at, ..)| *at == n) {
            let at = delay::position(name).expect("a delay parameter");
            values.0[at] = parameters[at].plain(Normalized::new(*value));
        }
        let mut was = None;
        if crate::rebuilds(&before, &values) {
            was = Some(std::mem::replace(&mut chain, crate::chain(&values, config)));
        } else if values != before {
            crate::sync(&mut chain, &values, config);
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
    let places = crate::places();
    assert_eq!(places.len(), delay::PARAMETER_COUNT);
    for (at, name) in places {
        assert_eq!(delay::position(&name), Some(at), "{name}");
    }
}

#[test]
fn it_plays_what_delay_dsp_plays_called_directly_through_parameter_and_profile_changes() {
    // The time first, short (about 100 ms: it glides there), changes far
    // enough apart and far enough before the next profile (a new chain
    // starts with no repeats) that each is heard in the repeats after it.
    let changes = [
        (2, id::TIME_LEFT, 0.3),
        (5, id::MIX, 0.8),
        (50, id::FEEDBACK, 0.7),
        (30, id::LINK, 0.0),
        (40, id::TIME_RIGHT, 0.35),
        (60, id::TONE, 0.3),
        (80, id::DUCK, 0.5),
        (120, id::PROFILE, profile("tape")),
        (130, id::WOW, 0.5),
        (150, id::FLUTTER, 0.4),
        (170, id::DRIVE, 0.6),
        // No tempo on a block yet: synced, it plays its free time.
        (190, id::TIME_SYNC, 1.0),
        (200, id::NOTE_LEFT, 0.2),
        (260, id::PROFILE, profile("filter")),
        (270, id::CHARACTER_A, 0.9),
        (280, id::FEEDBACK, 0.9),
    ];
    let engine = through_the_engine(400, &changes);
    let direct = by_hand(400, &changes);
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
    // All dry from the start: the impulse comes out where the delay puts the dry sound.
    let mut values = Values::default();
    values.0[delay::position(id::MIX).unwrap()] = 0.0;
    let (_controller, mut delay) = Delay::with_values(values, RATE, FRAMES);
    let mut rig = Rig::new(&delay, &FORMAT);
    let mut heard = Vec::new();
    let mut block = Block::new(0, FRAMES, RATE);
    for n in 0..4 {
        rig.clear_inputs(FRAMES);
        if n == 1 {
            for channel in 0..2 {
                rig.input::<Audio>(0).unwrap().channel_mut(channel)[100] = 1.0;
            }
        }
        rig.run(&mut delay, &block);
        heard.extend_from_slice(rig.output::<Audio>(0).unwrap().channel(0));
        block = block.next();
    }
    let peak = heard
        .iter()
        .enumerate()
        .fold((0, 0.0_f32), |best, (k, s)| if s.abs() > best.1 { (k, s.abs()) } else { best });
    assert!(peak.1 > 0.5, "the dry impulse came through: {}", peak.1);
    assert_eq!(
        peak.0 as u32 - (FRAMES + 100),
        delay.latency(),
        "the impulse lands {} frames late",
        peak.0 as i64 - i64::from(FRAMES + 100)
    );
    assert_eq!(delay.latency(), 0);
}

/// Only the repeats of `input`, the same on both sides, from a delay of
/// 200 ms on the left and `right` ms on the right, which plays `late` ms late.
fn repeats(right: f64, late: f64, feedback: f64, blocks: usize, mut input: impl FnMut() -> f32) -> [Vec<f32>; 2] {
    let mut values = Values::default();
    for (id, value) in [
        (id::LINK, 0.0),
        (id::TIME_SYNC, 0.0),
        (id::TIME_LEFT, 200.0),
        (id::TIME_RIGHT, right),
        (id::RIGHT_LATE, late),
        (id::FEEDBACK, feedback),
        (id::MIX, 1.0),
    ] {
        values.0[delay::position(id).unwrap()] = value;
    }
    let (_controller, mut delay) = Delay::with_values(values, RATE, FRAMES);
    let mut rig = Rig::new(&delay, &FORMAT);
    let mut block = Block::new(0, FRAMES, RATE);
    let mut out = [Vec::new(), Vec::new()];
    for _ in 0..blocks {
        rig.clear_inputs(FRAMES);
        for k in 0..FRAMES as usize {
            let x = input();
            let sound = rig.input::<Audio>(0).unwrap();
            sound.channel_mut(0)[k] = x;
            sound.channel_mut(1)[k] = x;
        }
        rig.run(&mut delay, &block);
        let played = rig.output::<Audio>(0).unwrap();
        for (channel, out) in out.iter_mut().enumerate() {
            out.extend_from_slice(played.channel(channel));
        }
        block = block.next();
    }
    out
}

/// How loud what differs between the two sides is, against what they share,
/// in dB, from noise in the middle.
fn side_over_middle(late: f64) -> f64 {
    let mut seed = 1_u32;
    let [left, right] = repeats(200.0, late, 0.0, 200, || {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (f64::from(seed >> 8) / f64::from(1_u32 << 24) - 0.5) as f32 * 0.5
    });
    let (mut side, mut middle) = (0.0, 0.0);
    // Both sides repeat by now, their 200 ms well past.
    for (l, r) in left.iter().zip(&right).skip(60 * FRAMES as usize) {
        side += f64::from(l - r).powi(2);
        middle += f64::from(l + r).powi(2);
    }
    10.0 * (side / middle).log10()
}

/// What a delay taken over from another maker counts on.
#[test]
fn the_right_side_played_late_is_wide_and_played_with_the_left_it_is_not() {
    let wide = side_over_middle(8.0);
    assert!(wide.abs() < 1.5, "8 ms late: {wide:.1} dB");
    let together = side_over_middle(0.0);
    assert!(together < -60.0, "both together: {together:.1} dB");
}

/// How late the right side is stays the same from repeat to repeat: it's
/// added to what is heard, not to what goes round.
#[test]
fn the_right_side_is_as_late_at_the_fifth_repeat_as_at_the_first() {
    let late_by = |right: f64, late: f64| -> Vec<f64> {
        let mut first = true;
        let out = repeats(right, late, 0.7, 210, || f32::from(std::mem::take(&mut first)));
        let loudest = |side: &[f32], from: usize| {
            let part = side[from..from + 9_600].iter().enumerate();
            part.max_by(|a, b| a.1.abs().total_cmp(&b.1.abs())).unwrap().0 as f64
        };
        // Each repeat with 100 ms on either side of it.
        (1..=5)
            .map(|n| n * 9_600 - 4_800)
            .map(|from| (loudest(&out[1], from) - loudest(&out[0], from)) / 48.0)
            .collect()
    };
    for late in [0.0, 8.0, 20.0] {
        for (n, by) in late_by(200.0, late).into_iter().enumerate() {
            assert!((by - late).abs() < 0.2, "{late} ms late, repeat {}: {by:.2} ms", n + 1);
        }
    }
    // A shorter loop on the right runs ahead of the left further each time.
    let drift = late_by(192.0, 8.0);
    assert!((drift[0]).abs() < 0.2 && (drift[4] + 32.0).abs() < 0.5, "{drift:?}");
}

#[test]
fn a_parameter_it_doesnt_have_is_refused_by_name_and_number() {
    let (controller, _) = Delay::new(RATE, FRAMES);
    assert!(matches!(
        controller.set(&ParameterId::name("decay"), Normalized::new(0.5)),
        Err(DelayError::NoSuchParameter { .. })
    ));
    assert!(matches!(
        controller.set_index(delay::PARAMETER_COUNT as u32, Normalized::new(0.5)),
        Err(DelayError::NoSuchParameter { .. })
    ));
    controller
        .set_index(delay::position(id::MIX).unwrap() as u32, Normalized::new(0.25))
        .unwrap();
    assert_eq!(controller.values().get(id::MIX), 0.25);
}

#[test]
fn a_slots_values_are_the_whole_truth_and_a_value_taken_off_goes_back_to_its_default() {
    let (controller, _) = Delay::new(RATE, FRAMES);
    let (mix, feedback) = (
        delay::position(id::MIX).unwrap() as u32,
        delay::position(id::FEEDBACK).unwrap() as u32,
    );
    controller
        .set_all([
            (mix, Normalized::new(1.0)),
            (feedback, Normalized::new(0.5)),
            (9_999, Normalized::new(0.1)),
        ])
        .unwrap();
    assert_eq!(controller.values().get(id::MIX), 1.0);
    assert!((controller.values().get(id::FEEDBACK) - 0.55).abs() < 1e-12);
    controller.set_all([(feedback, Normalized::new(0.5))]).unwrap();
    assert_eq!(controller.values().get(id::MIX), 0.35, "the contract's default mix");
}

#[test]
fn processing_allocates_nothing_while_another_thread_changes_its_parameters_and_profile() {
    let (controller, mut delay) = Delay::new(RATE, FRAMES);
    let done = Arc::new(AtomicBool::new(false));
    let changes = Arc::new(AtomicU32::new(0));
    let turner = {
        let (done, changes) = (done.clone(), changes.clone());
        thread::spawn(move || {
            let mut n = 0_u32;
            while !done.load(Ordering::Relaxed) {
                let value = Normalized::new(f64::from(n % 100) / 100.0);
                // Every parameter, the profile among them; a profile change
                // that can't be sent yet waits for the next try.
                let _ = controller.set_index(n % delay::PARAMETER_COUNT as u32, value);
                controller.collect();
                n += 1;
                changes.store(n, Ordering::Relaxed);
            }
        })
    };
    let mut rig = Rig::new(&delay, &FORMAT);
    // On a busy machine all the blocks can be played before the thread starts.
    while changes.load(Ordering::Relaxed) == 0 {
        thread::yield_now();
    }
    let before = changes.load(Ordering::Relaxed);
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
            rig.run(&mut delay, &block);
            peak = rig
                .output::<Audio>(0)
                .map_or(peak, |out| out.channel(0).iter().fold(peak, |p, s| p.max(s.abs())));
            block = block.next();
        }
        peak
    });
    let changes = changes.load(Ordering::Relaxed) - before;
    done.store(true, Ordering::Relaxed);
    turner.join().unwrap();
    assert!(changes > 0 && peak > 0.0, "it played while {changes} changes were made");
}

/// Every profile, every parameter in turn, each set to three values, one on
/// top of the other: the audio thread allocates nothing in the blocks after
/// (a new chain's engines are built by the controller). The profile itself
/// goes last, so each profile's own parameters are the ones measured.
#[test]
fn no_parameter_of_any_profile_allocates_on_the_audio_thread() {
    let mut allocated = Vec::new();
    for profile in 0..delay::profiles::PROFILES.len() {
        for value in [0.0, 0.37, 1.0] {
            let mut values = Values::default();
            values.0[0] = profile as f64;
            let (controller, mut delay) = Delay::with_values(values, RATE, FRAMES);
            let mut rig = Rig::new(&delay, &FORMAT);
            let mut block = Block::new(0, FRAMES, RATE);
            rig.clear_inputs(FRAMES);
            rig.run(&mut delay, &block);
            block = block.next();
            for index in (1..delay::PARAMETER_COUNT as u32).chain([0]) {
                controller.set_index(index, Normalized::new(value)).expect("a delay parameter");
                let ((), calls) = architect::rt::allocator_calls(|| {
                    for _ in 0..3 {
                        rig.clear_inputs(FRAMES);
                        rig.run(&mut delay, &block);
                        block = block.next();
                    }
                });
                controller.collect();
                if calls > 0 {
                    allocated.push(format!(
                        "{} {:?} = {value}: {calls}",
                        delay::profiles::PROFILES[profile].id,
                        delay::parameters()[index as usize].id
                    ));
                }
            }
        }
    }
    assert!(allocated.is_empty(), "{}", allocated.join("\n"));
}

#[test]
fn the_tone_is_a_high_cut_from_500_hz_to_20_khz_even_in_pitch() {
    assert!((crate::tone_hz(0.0) - 500.0).abs() < 1e-9);
    assert!((crate::tone_hz(1.0) - 20_000.0).abs() < 1e-6);
    assert!((crate::tone_hz(0.5) - 3_162.277_660_168_379).abs() < 1e-6);
    assert_eq!(crate::tone_hz(-1.0), 500.0);
}

#[test]
fn mix_events_follow_their_frames_across_buffer_sizes() {
    fn play(size: u32) -> Vec<f32> {
        let (_controller, mut delay) = Delay::new(RATE, size);
        let mut rig = Rig::new(
            &delay,
            &Format {
                max_frames: size,
                ..FORMAT
            },
        );
        let mut out = Vec::new();
        let mut block = Block::new(0, size, RATE);
        let index = delay::position(id::MIX).unwrap() as u32;
        for _ in 0..4096 / size {
            rig.clear_inputs(size);
            let sound = rig.input::<Audio>(0).unwrap();
            for channel in 0..2 {
                sound.channel_mut(channel).fill(0.3);
            }
            architect::rt::assert_no_alloc(|| {
                for (when, value) in [(0, 0.), (159, 0.6), (401, 0.2), (1091, 0.9), (2563, 0.1)] {
                    if (block.start..block.start + u64::from(size)).contains(&when) {
                        delay.automate(when, index, value);
                    }
                }
                rig.run(&mut delay, &block);
            });
            out.extend_from_slice(rig.output::<Audio>(0).unwrap().channel(0));
            block = block.next();
        }
        out
    }
    let small = play(128);
    assert_ne!(small[0], small[250]);
    for size in [256, 1024] {
        let large = play(size);
        assert_eq!(small.iter().zip(&large).position(|(a, b)| a != b), None);
    }
}
