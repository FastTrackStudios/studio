use crate::graph_with_workers;
use audio::Audio;
use processor::{Format, Inputs, Outputs, Port, Processor};
use time::{Block, SampleRate};

const FRAMES: u32 = 128;
const FORMAT: Format = Format {
    max_frames: FRAMES,
    channels: 2,
    events: 8,
};
const RATE: SampleRate = SampleRate::constant(48_000);

#[test]
fn a_pumped_clock_runs_once_and_wakes_the_mix_in_the_same_block_and_allocates_nothing() {
    struct Clock(u32);
    impl Processor for Clock {
        fn name(&self) -> &'static str {
            "clock"
        }
        fn ports(&self) -> &[Port] {
            const PORTS: &[Port] = &[Port::output::<Audio>("out")];
            PORTS
        }
        fn process(&mut self, _: &Block, _: &Inputs<'_>, outputs: &mut Outputs<'_>) {
            self.0 += 1;
            outputs.get_mut::<Audio>(0).unwrap().channel_mut(0)[0] = self.0 as f32;
        }
    }

    use crate::Pumped;
    for workers in [0, 3] {
        let (mut graph, mut player) = graph_with_workers(FORMAT, 16, workers);
        let clock = graph.add(Clock(0)).unwrap();
        let follower = graph.add_outlet::<Audio>().unwrap();
        let mix = graph.add_outlet::<Audio>().unwrap();
        graph.connect(clock, "out", follower, "in").unwrap();
        graph.connect(clock, "out", mix, "in").unwrap();
        graph.commit().unwrap();
        let mut block = Block::new(0, FRAMES, RATE);
        assert_eq!(player.pump::<Audio>(&block, clock, follower, |_| true), Pumped::Nothing);
        player.process(&block).unwrap();
        let before = player.output::<Audio>(mix, 0).unwrap().channel(0)[0];
        block = block.next();
        architect::rt::assert_no_alloc(|| {
            assert_eq!(player.pump::<Audio>(&block, clock, follower, |_| true), Pumped::Clock);
            assert_eq!(player.output::<Audio>(mix, 0).unwrap().channel(0)[0], before);
            assert_eq!(
                player.output::<Audio>(follower, 0).unwrap().channel(0),
                player.output::<Audio>(clock, 0).unwrap().channel(0)
            );
            block = block.next();
            let mut first = None;
            assert_eq!(
                player.pump::<Audio>(&block, clock, follower, |audio| {
                    first = Some(audio.channel(0)[0]);
                    false
                }),
                Pumped::Whole
            );
            assert_eq!(Some(player.output::<Audio>(mix, 0).unwrap().channel(0)[0]), first);
            assert_eq!(first, Some(3.0));
            assert_eq!(player.quiet_tail(FRAMES), None);
        });
        graph.commit().unwrap();
        assert_eq!(player.pump::<Audio>(&block.next(), clock, follower, |_| true), Pumped::Nothing);
    }
}

#[test]
fn a_gap_in_a_declared_tail_does_not_end_it() {
    use processor::sleep::{Status, Tail};
    struct Echo(Tail);
    impl Processor for Echo {
        fn name(&self) -> &'static str {
            "echo"
        }
        fn ports(&self) -> &[Port] {
            &[]
        }
        fn process(&mut self, _: &Block, _: &Inputs<'_>, _: &mut Outputs<'_>) {}
        fn status(&self) -> Status {
            Status::Tail(self.0)
        }
    }
    let (mut graph, mut player) = graph_with_workers(FORMAT, 8, 0);
    let block = Block::new(0, FRAMES, RATE);
    graph.add(Echo(Tail::Finite(240_000))).unwrap();
    graph.commit().unwrap();
    player.process(&block).unwrap();
    assert_eq!(player.quiet_tail(FRAMES), Some(240_000));
    graph.add(Echo(Tail::Infinite)).unwrap();
    graph.commit().unwrap();
    player.process(&block.next()).unwrap();
    assert_eq!(player.quiet_tail(FRAMES), None);
}

#[test]
fn a_sound_that_stands_still_is_quiet_and_one_that_moves_is_not() {
    struct Bias(f32);
    impl Processor for Bias {
        fn name(&self) -> &'static str {
            "bias"
        }
        fn ports(&self) -> &[Port] {
            const PORTS: &[Port] = &[Port::output::<Audio>("out")];
            PORTS
        }
        fn process(&mut self, _: &Block, _: &Inputs<'_>, outputs: &mut Outputs<'_>) {
            let sound = outputs.get_mut::<Audio>(0).unwrap().channel_mut(1);
            for (frame, sample) in sound.iter_mut().enumerate() {
                *sample = 0.01 + self.0 * frame as f32;
            }
        }
    }
    for (moves, quiet) in [(0., Some(0)), (1e-9, None), (f32::NAN, None)] {
        let (mut graph, mut player) = graph_with_workers(FORMAT, 8, 0);
        graph.add(Bias(moves)).unwrap();
        graph.commit().unwrap();
        player.process(&Block::new(0, FRAMES, RATE)).unwrap();
        assert_eq!(player.quiet_tail(FRAMES), quiet);
    }
}
