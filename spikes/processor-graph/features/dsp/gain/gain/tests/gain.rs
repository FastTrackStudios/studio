use audio::Audio;
use processor::{Format, Rig, conformance};
use time::{Block, SampleRate};

const FORMAT: Format = Format { max_frames: 8, channels: 2, events: 0 };

fn block(n: u64) -> Block {
    Block::new(n * 4, 4, SampleRate(48_000))
}

#[test]
fn it_passes_the_conformance_checks() {
    assert_eq!(conformance(&mut gain::gain(1.0).1, &FORMAT), Ok(()));
}

#[test]
fn an_impulse_comes_out_on_the_frame_it_went_in_scaled() {
    let (_, mut processor) = gain::gain(0.5);
    let mut rig = Rig::new(&processor, &FORMAT);
    rig.input::<Audio>(0).unwrap().channel_mut(1)[2] = 1.0;
    rig.run(&mut processor, &block(0));
    assert_eq!(&rig.output::<Audio>(0).unwrap().channel(1)[..4], [0.0, 0.0, 0.5, 0.0], "latency 0, as declared");
}

#[test]
fn a_new_level_is_reached_in_a_straight_line_over_one_block_then_held() {
    let (controller, mut processor) = gain::gain(1.0);
    let mut rig = Rig::new(&processor, &FORMAT);
    rig.input::<Audio>(0).unwrap().channel_mut(0)[..4].copy_from_slice(&[1.0; 4]);
    controller.set_level(0.0); // from any thread
    rig.run(&mut processor, &block(0));
    assert_eq!(&rig.output::<Audio>(0).unwrap().channel(0)[..4], [0.75, 0.5, 0.25, 0.0]);
    rig.run(&mut processor, &block(1));
    assert_eq!(&rig.output::<Audio>(0).unwrap().channel(0)[..4], [0.0; 4]);
}
