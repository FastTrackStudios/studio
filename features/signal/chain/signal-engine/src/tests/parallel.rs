//! A patch of several lanes, by hand: a split, two amps side by side and
//! a sum (old Signal's "Deluxe + AC30"), its output compared with what the
//! lanes must make, and the run counted for allocations.

#[allow(dead_code)]
#[path = "patches/blocks.rs"]
mod blocks;

use audio::Audio;
use processor::{Format, Rig};
use signal::{Block as SignalBlock, Chain, Layer, LayerSend, Patches};
use crate::patches::{PatchesProcessor, build};
use time::Block;

use blocks::{make, making};

// The counting allocator is installed once for the crate's tests, in `src/tests.rs`.
const FORMAT: Format = Format { max_frames: 128, channels: 2, events: 256 };

fn gain(id: &str, level: f64) -> SignalBlock {
    let mut block = SignalBlock::signal(id, "gain");
    block.params.insert("gain".into(), level);
    block
}

fn layer(name: &str, input: bool, blocks: Vec<SignalBlock>) -> Layer {
    Layer {
        name: name.into(),
        input: if input { vec![0, 1] } else { Vec::new() },
        blocks,
        ..Layer::default()
    }
}

/// Main (×2) → Amp L (×3) and, by a send, Amp R (×5), each at −6 dB,
/// both into Post (×0.5), Post to the output.
fn split_and_sum() -> Chain {
    let half = -20.0 * 2f32.log10();
    let mut main = layer("Main", true, vec![gain("pre", 2.0)]);
    main.to = Some("Amp L".into());
    main.sends = vec![LayerSend::to("Amp R", 0.0)];
    let mut amp_l = layer("Amp L", false, vec![gain("amp", 3.0)]);
    amp_l.to = Some("Post".into());
    amp_l.gain_db = half;
    let mut amp_r = layer("Amp R", false, vec![gain("amp-r", 5.0)]);
    amp_r.to = Some("Post".into());
    amp_r.gain_db = half;
    // Declared before the lanes that feed it: the order is the routing's.
    let post = layer("Post", false, vec![gain("post", 0.5)]);
    Chain {
        name: "parallel".into(),
        inputs: 2,
        outputs: 2,
        lanes: vec![post, main, amp_l, amp_r],
        macros: Vec::new(),
        bypass: false,
    }
}

fn rig(chain: Chain) -> (std::sync::Arc<crate::patches::PatchesControl>, PatchesProcessor) {
    let patches = Patches {
        patches: vec![("a/1".to_owned(), chain)],
        playing: "a/1".into(),
    };
    build(&patches, making(), make()).expect("the rig builds")
}

/// Blocks of a steady `level` through `rig`: the last frame of each channel.
fn play(rig: &mut PatchesProcessor, buffers: &mut Rig, blocks: u64, level: f32) -> [f32; 2] {
    let mut last = [0.0; 2];
    for n in 0..blocks {
        if let Some(input) = buffers.input::<Audio>(0) {
            for channel in input.channels_mut() {
                channel[..128].fill(level);
            }
        }
        buffers.run(rig, &Block::new(n * 128, 128, making().rate));
        let out = buffers.output::<Audio>(0).expect("an output");
        last = [out.channel(0)[127], out.channel(1)[127]];
    }
    last
}

#[test]
fn two_lanes_in_parallel_are_summed_at_their_gains() {
    let (control, mut rig) = rig(split_and_sum());
    let mut buffers = Rig::new(&rig, &FORMAT);
    // 0.1 × 2 = 0.2 into both amps; (0.2·3 + 0.2·5) / 2 = 0.8; × 0.5 = 0.4.
    let both = play(&mut rig, &mut buffers, 2, 0.1);
    assert!((both[0] - 0.4).abs() < 1e-5 && (both[1] - 0.4).abs() < 1e-5, "both amps: {both:?}");
    // The second amp switched off passes its input: 0.2·3/2 + 0.2/2 = 0.4, × 0.5.
    assert!(control.bypass("a/1", "amp-r", true));
    let one = play(&mut rig, &mut buffers, 2, 0.1);
    assert!((one[0] - 0.2).abs() < 1e-5, "Amp R bypassed: {one:?}");
    // Every block of every lane is reached by its id.
    assert!(control.set("a/1", "amp-r", "gain", 1.0));
    assert!(control.bypass("a/1", "amp-r", false));
    let set = play(&mut rig, &mut buffers, 2, 0.1);
    assert!((set[0] - 0.2).abs() < 1e-5, "Amp R at 1: {set:?}");
}

#[test]
fn one_lane_plays_as_it_always_did() {
    let chain = Chain::serial("one", vec![gain("a", 2.0), gain("b", 0.25)]);
    let (_, mut rig) = rig(chain);
    let mut buffers = Rig::new(&rig, &FORMAT);
    let out = play(&mut rig, &mut buffers, 2, 0.5);
    assert_eq!(out, [0.25, 0.25], "a plain chain, in place");
}

#[test]
fn a_routing_loop_goes_to_the_output() {
    let mut a = layer("A", true, vec![gain("a", 1.0)]);
    a.to = Some("B".into());
    let mut b = layer("B", false, vec![gain("b", 1.0)]);
    b.to = Some("A".into());
    let chain = Chain { lanes: vec![a, b], ..split_and_sum() };
    let (_, mut rig) = rig(chain);
    let mut buffers = Rig::new(&rig, &FORMAT);
    let out = play(&mut rig, &mut buffers, 2, 0.5);
    assert!(out[0].is_finite() && out[0] > 0.0, "the loop's lanes are heard: {out:?}");
}

/// Every block counted on its own, the hold row's toggle switching Amp R
/// off and on between blocks, on the control side, where it belongs: the
/// switch takes the control side's lock, which is not the audio thread's
/// business and on some platforms allocates the first time.
#[test]
fn running_parallel_lanes_allocates_nothing() {
    let (control, mut rig) = rig(split_and_sum());
    let mut buffers = Rig::new(&rig, &FORMAT);
    let _ = play(&mut rig, &mut buffers, 1, 0.1);
    let mut levels = Vec::with_capacity(200);
    for n in 0..200 {
        match n {
            100 => assert!(control.bypass("a/1", "amp-r", true)),
            150 => assert!(control.bypass("a/1", "amp-r", false)),
            _ => {}
        }
        levels.push(architect::rt::assert_no_alloc(|| play(&mut rig, &mut buffers, 1, 0.1))[0]);
    }
    assert!((levels[120] - 0.2).abs() < 1e-5, "Amp R switched off: {}", levels[120]);
    assert!((levels[199] - 0.4).abs() < 1e-5, "and on again: {}", levels[199]);
}
