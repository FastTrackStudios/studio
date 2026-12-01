//! `process` never allocates or frees, counted on the thread that runs it.

use audio::Audio;
use metronome::Metronome;
use processor::{Format, Rig};
use time::{Block, SampleRate, Samples};
use transport::{Timeline, TimelineEvent};

architect::rt::count_allocations!();

#[test]
fn processing_allocates_nothing() {
    let rate = SampleRate::constant(48_000);
    let mut metronome = Metronome::new(rate);
    let mut rig = Rig::new(
        &metronome,
        &Format {
            max_frames: 256,
            channels: 2,
            events: 8,
        },
    );
    let peak = architect::rt::assert_no_alloc(|| {
        let mut block = Block::new(0, 256, rate);
        let mut peak = 0.0_f32;
        for n in 0..10_000_i64 {
            rig.clear_inputs(256);
            if let Some(input) = rig.input::<Timeline>(0) {
                input.push(TimelineEvent {
                    offset: 0,
                    position: Samples(n * 256),
                    playing: true,
                    bpm: 400.0,
                    metronome: true,
                });
            }
            rig.run(&mut metronome, &block);
            peak = rig
                .output::<Audio>(0)
                .map_or(peak, |out| out.channel(0).iter().fold(peak, |peak, sample| peak.max(sample.abs())));
            block = block.next();
        }
        peak
    });
    assert_eq!(peak, metronome::LEVEL, "it clicked");
}
