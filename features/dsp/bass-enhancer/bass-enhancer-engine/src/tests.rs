processor_conformance::suite!(|| crate::BassEnhancer::new(time::SampleRate::constant(48_000)).1);

#[test]
fn its_envelopes_are_heard() {
    processor_conformance::check_rides(
        || crate::BassEnhancer::new(time::SampleRate::constant(48_000)),
        |controller, index, value| controller.set_all([(index, value)]),
        &bass_enhancer::parameters(),
        &[("boost", 0.9), ("output", 0.2)],
        &["oversampling"],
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

#[test]
fn bass_enhancer_spectra_show_input_and_isolated_return() {
    let rate = SampleRate::constant(48000);
    let (controller, mut dsp) = crate::BassEnhancer::new(rate);
    let read = controller.reader();
    let mut rig = Rig::new(
        &dsp,
        &Format {
            max_frames: 256,
            channels: 2,
            events: 8,
        },
    );
    let mut block = Block::new(0, 256, rate);
    for boost in [0., 0.6] {
        controller.set_index(2, Normalized::new(boost)).unwrap();
        let _ = read();
        for i in 0..40 {
            rig.clear_inputs(256);
            for (j, x) in rig.input::<audio::Audio>(0).unwrap().channel_mut(0).iter_mut().enumerate() {
                *x = ((i * 256 + j) as f32 * std::f32::consts::TAU / 800.).sin() * 0.4;
            }
            rig.run(&mut dsp, &block);
            block = block.next();
        }
        let feeds = read();
        assert!(feeds[0].1.iter().any(|&v| v > -40.));
        assert_eq!(feeds[1].1.iter().any(|&v| v > -60.), boost > 0.);
    }
}

#[test]
fn bass_enhancer_follows_note_on_at_its_sample_and_reports_oversampling_delay() {
    use processor::Processor;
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
    controller.set_all([(9, Normalized::new(1.)), (7, Normalized::new(1.))]);
    assert_eq!(controller.latency(), 3);
    let mut reference = bass_enhancer_dsp::Enhancer::new(48000.);
    reference.set(controller.values().0);
    rig.clear_inputs(256);
    rig.input::<audio::Audio>(0).unwrap().channel_mut(0).fill(0.25);
    rig.input::<midi::Midi>(1).unwrap().push(midi::MidiEvent::note_on(103, 0, 28, 100));
    rig.run(&mut dsp, &Block::new(0, 256, rate));
    assert_eq!(dsp.latency(), 3);
    for (i, sample) in rig.output::<audio::Audio>(0).unwrap().channel(0).iter().enumerate() {
        if i == 103 {
            reference.note_on(28);
        }
        assert_eq!(*sample, reference.tick([0.25, 0.]).0[0]);
    }
}

#[test]
fn oversampling_keeps_the_delay_the_graph_has_compensated() {
    use processor::Processor;
    let rate = SampleRate::constant(48_000);
    let (controller, mut dsp) = crate::BassEnhancer::new(rate);
    let mut rig = Rig::new(&dsp, &processor_conformance::FORMAT);
    let mut block = Block::new(0, 128, rate);
    let index = crate::OVERSAMPLING as u32;
    for (setting, delay) in [(0., 0), (1., 3), (0., 0)] {
        controller.set_index(index, Normalized::new(setting)).unwrap();
        dsp.automate(block.start, index, 1. - setting);
        rig.clear_inputs(block.frames);
        rig.run(&mut dsp, &block);
        assert_eq!(controller.latency(), delay);
        assert_eq!(dsp.latency(), delay);
        dsp.release_automation();
        block = block.next();
    }
}
