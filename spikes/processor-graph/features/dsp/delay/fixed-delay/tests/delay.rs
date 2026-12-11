use audio::Audio;
use fixed_delay::FixedDelay;
use processor::{Format, Processor, Rig, conformance};
use time::{Block, SampleRate};

const FORMAT: Format = Format { max_frames: 64, channels: 2, events: 0 };

#[test]
fn it_passes_the_conformance_checks() {
    assert_eq!(conformance(&mut FixedDelay::new(100, &FORMAT), &FORMAT), Ok(()));
}

/// Feed one impulse at frame 0 and find the frame it comes out on.
fn measured_latency(processor: &mut dyn Processor) -> Option<u64> {
    let mut rig = Rig::new(processor, &FORMAT);
    rig.input::<Audio>(0)?.channel_mut(0)[0] = 1.0;
    let mut block = Block::new(0, 64, SampleRate(48_000));
    for _ in 0..10 {
        rig.run(processor, &block);
        let out = rig.output::<Audio>(0)?.channel(0);
        if let Some(n) = out[..64].iter().position(|sample| *sample != 0.0) {
            return Some(block.start + n as u64);
        }
        rig.clear_inputs(64);
        block = block.next();
    }
    None
}

#[test]
fn its_measured_latency_is_its_declared_latency() {
    for frames in [0, 1, 63, 64, 100, 300] {
        let mut delay = FixedDelay::new(frames, &FORMAT);
        assert_eq!(measured_latency(&mut delay), Some(u64::from(delay.latency())), "a delay of {frames}");
    }
}
