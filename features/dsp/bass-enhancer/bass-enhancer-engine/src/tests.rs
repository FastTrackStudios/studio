processor_conformance::suite!(|| crate::BassEnhancer::new(time::SampleRate::constant(48_000)).1);

#[test]
fn its_envelopes_are_heard() {
    processor_conformance::its_envelopes_are_heard(
        || crate::BassEnhancer::new(time::SampleRate::constant(48_000)),
        |controller, index, value| controller.set_all([(index, value)]),
        &bass_enhancer::parameters(),
        &[("boost", 0.9), ("output", 0.2)],
    );
}
use parameters::Normalized;
use processor::{Format, Rig};
use time::{Block, SampleRate};
architect::rt::count_allocations!();
#[test]
fn bass_enhancer_automation_allocates_nothing() {
    let rate = SampleRate::constant(48000);
    let (controller, mut dsp) = crate::BassEnhancer::new(rate);
    let mut rig = Rig::new(
        &dsp,
        &Format {
            max_frames: 256,
            channels: 2,
            events: 8,
        },
    );
    let mut block = Block::new(0, 256, rate);
    for i in 0..bass_enhancer::DEFAULTS.len() {
        for value in [0.0, 0.37, 1.0] {
            controller.set_index(i as u32, Normalized::new(value)).unwrap();
            rig.clear_inputs(256);
            let (_, calls) = architect::rt::allocator_calls(|| rig.run(&mut dsp, &block));
            assert_eq!(calls, 0);
            block = block.next();
        }
    }
}
