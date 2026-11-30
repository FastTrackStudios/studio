//! The fader by hand: frames in, frames out, compared; no allocation while
//! the control side changes the mix; latency by impulse.

use audio::Audio;
use processor::{Format, Rig};
use time::{Block, SampleRate};
use track::Mix;
use track_fader::TrackFader;

architect::rt::count_allocations!();

const FORMAT: Format = Format {
    max_frames: 64,
    channels: 2,
    events: 0,
};

fn rig_with(fill: impl Fn(usize) -> f32) -> Rig {
    let (_, processor) = TrackFader::pair(Mix::UNITY);
    let mut rig = Rig::new(&processor, &FORMAT);
    let input = rig.input::<Audio>(0).unwrap();
    for channel in input.channels_mut() {
        for (n, sample) in channel.iter_mut().enumerate() {
            *sample = fill(n);
        }
    }
    rig
}

#[test]
fn each_side_is_multiplied_by_its_gain_from_the_next_block() {
    let (controller, mut processor) = TrackFader::pair(Mix::UNITY);
    let mut rig = rig_with(|n| n as f32);
    let block = Block::new(0, 64, SampleRate::constant(48_000));
    rig.run(&mut processor, &block);
    assert_eq!(rig.output::<Audio>(0).unwrap().channel(1)[5], 5.0, "unity");
    controller.follow(Mix { left: 0.5, right: 0.25 });
    rig.run(&mut processor, &block.next());
    let out = rig.output::<Audio>(0).unwrap();
    assert_eq!((out.channel(0)[5], out.channel(1)[5]), (2.5, 1.25));
    controller.follow(Mix::SILENT);
    rig.run(&mut processor, &block.next().next());
    assert!(rig.output::<Audio>(0).unwrap().channel(0).iter().all(|sample| *sample == 0.0));
}

#[test]
fn processing_allocates_nothing_while_the_mix_changes() {
    let (controller, mut processor) = TrackFader::pair(Mix::UNITY);
    let mut rig = rig_with(|_| 1.0);
    let mut block = Block::new(0, 64, SampleRate::constant(48_000));
    let mixer = std::thread::spawn(move || {
        for n in 0..10_000 {
            controller.follow(Mix {
                left: n as f32,
                right: 0.0,
            });
        }
    });
    architect::rt::assert_no_alloc(|| {
        for _ in 0..10_000 {
            rig.run(&mut processor, &block);
            block = block.next();
        }
    });
    mixer.join().unwrap();
}

#[test]
fn its_latency_is_what_it_declares() {
    let (_, mut processor) = TrackFader::pair(Mix::UNITY);
    let mut rig = rig_with(|n| if n == 7 { 1.0 } else { 0.0 });
    rig.run(&mut processor, &Block::new(0, 64, SampleRate::constant(48_000)));
    let out = rig.output::<Audio>(0).unwrap().channel(0);
    let measured = out.iter().position(|sample| *sample == 1.0).unwrap() - 7;
    assert_eq!(measured as u32, processor::Processor::latency(&processor));
}
