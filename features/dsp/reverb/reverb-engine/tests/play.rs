//! `process`, called by hand: the reverb on the engine plays exactly what
//! reverb-dsp's chain plays called directly, parameter changes included;
//! its declared latency is what an impulse measures; and nothing is
//! allocated while another thread changes its parameters.

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
};

use audio::Audio;
use dsp_core::audio::Processor as _;
use parameters::{Normalized, ParameterId};
use processor::{Format, Processor, Rig};
use reverb_dsp::AlgorithmType;
use reverb_engine::{Reverb, Settings, ids};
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

/// Run `blocks` blocks through the engine's reverb, setting `changes`
/// (block, parameter, normalized value) before their block.
fn through_the_engine(algorithm: AlgorithmType, blocks: usize, changes: &[(usize, &str, f64)]) -> [Vec<f32>; 2] {
    let (controller, mut reverb) = Reverb::new(algorithm, RATE, FRAMES);
    let mut rig = Rig::new(&reverb, &FORMAT);
    let mut out = [Vec::new(), Vec::new()];
    let mut block = Block::new(0, FRAMES, RATE);
    for n in 0..blocks {
        for (at, id, value) in changes.iter().filter(|(at, ..)| *at == n) {
            let _ = at;
            controller.set(&ParameterId::name(*id), Normalized::new(*value)).expect("a reverb parameter");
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
    }
    out
}

/// The same, through reverb-dsp's chain called directly.
fn by_hand(algorithm: AlgorithmType, blocks: usize, changes: &[(usize, &str, f64)]) -> [Vec<f32>; 2] {
    let mut settings = Settings::default();
    let mut chain = reverb_engine::chain(algorithm, RATE, FRAMES, &settings);
    let parameters = ids::parameters();
    let mut out = [Vec::new(), Vec::new()];
    for n in 0..blocks {
        let mut changed = false;
        for (_, id, value) in changes.iter().filter(|(at, ..)| *at == n) {
            let parameter = parameters.iter().find(|p| p.id == ParameterId::name(*id)).unwrap();
            let plain = parameter.plain(Normalized::new(*value));
            match *id {
                ids::MIX => settings.mix = plain,
                ids::DECAY => settings.decay = plain,
                ids::PREDELAY => settings.predelay_ms = plain,
                other => panic!("not used here: {other}"),
            }
            changed = true;
        }
        if changed {
            settings.apply(&mut chain);
        }
        let range = n * FRAMES as usize..(n + 1) * FRAMES as usize;
        let mut left: Vec<f64> = range.clone().map(|k| f64::from(input(k, 0))).collect();
        let mut right: Vec<f64> = range.map(|k| f64::from(input(k, 1))).collect();
        chain.process(&mut left, &mut right);
        out[0].extend(left.iter().map(|s| *s as f32));
        out[1].extend(right.iter().map(|s| *s as f32));
    }
    out
}

#[test]
fn it_plays_what_reverb_dsp_plays_called_directly_through_parameter_changes() {
    let changes = [(10, ids::MIX, 0.8), (20, ids::DECAY, 0.9), (30, ids::PREDELAY, 0.05)];
    for algorithm in [AlgorithmType::Plate, AlgorithmType::Hall, AlgorithmType::Room] {
        let engine = through_the_engine(algorithm, 60, &changes);
        let direct = by_hand(algorithm, 60, &changes);
        assert!(engine[0].iter().any(|s| s.abs() > 1e-4), "{algorithm:?} played");
        for channel in 0..2 {
            if let Some(k) = engine[channel].iter().zip(&direct[channel]).position(|(a, b)| a.to_bits() != b.to_bits()) {
                panic!("{algorithm:?} channel {channel}: first difference at frame {k}: {} against {}", engine[channel][k], direct[channel][k]);
            }
        }
    }
}

#[test]
fn its_declared_latency_is_what_an_impulse_measures() {
    // All dry: the impulse comes out where the reverb puts the dry sound.
    let (controller, mut reverb) = Reverb::new(AlgorithmType::Plate, RATE, FRAMES);
    controller.set(&ParameterId::name(ids::MIX), Normalized::new(0.0)).unwrap();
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
    let peak = heard.iter().enumerate().fold((0, 0.0_f32), |best, (k, s)| if s.abs() > best.1 { (k, s.abs()) } else { best });
    assert_eq!(peak.0 as u32 - (FRAMES + 100), reverb.latency(), "the impulse lands {} frames late", peak.0 as i64 - i64::from(FRAMES + 100));
    assert_eq!(reverb.latency(), 0);
}

#[test]
fn a_parameter_it_doesnt_have_is_refused_by_name_and_number() {
    let (controller, _) = Reverb::new(AlgorithmType::Plate, RATE, FRAMES);
    assert!(controller.set(&ParameterId::name("shimmer"), Normalized::new(0.5)).is_err());
    assert!(controller.set_index(7, Normalized::new(0.5)).is_err());
    controller.set_index(0, Normalized::new(0.25)).unwrap();
    assert_eq!(controller.settings().mix, 0.25, "index 0 is the mix");
}

#[test]
fn processing_allocates_nothing_while_another_thread_changes_its_parameters() {
    let (controller, mut reverb) = Reverb::new(AlgorithmType::Plate, RATE, FRAMES);
    let done = Arc::new(AtomicBool::new(false));
    let turner = {
        let done = done.clone();
        thread::spawn(move || {
            let mut n = 0_u32;
            while !done.load(Ordering::Relaxed) {
                let value = Normalized::new(f64::from(n % 100) / 100.0);
                controller.set_index(n % 7, value).expect("one of its seven");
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
            peak = rig.output::<Audio>(0).map_or(peak, |out| out.channel(0).iter().fold(peak, |p, s| p.max(s.abs())));
            block = block.next();
        }
        peak
    });
    done.store(true, Ordering::Relaxed);
    let changes = turner.join().unwrap();
    assert!(changes > 0 && peak > 0.0, "it played while {changes} changes were made");
}
