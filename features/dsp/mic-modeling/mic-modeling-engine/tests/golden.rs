//! `mic-modeling-dsp`'s reference render (`tests/golden/mic__ld47k.golden`,
//! moved with it from old Studio) played through the engine's processor:
//! one second of capsule-pair noise through LD-47K at the same settings,
//! set as the contract's values, in blocks of 512 through `process`. The
//! engine hands the mic `f32` and takes `f32` back, so its output is the
//! reference rounded to `f32`: within the golden's tolerance (1e-6 of
//! peak), never bit-exact. It needs the private models, as the reference test
//! does: run with `--ignored` where they are (`assets.txt`).

use audio::Audio;
use dsp_core::golden::{Golden, signal};
use mic_modeling::id;
use mic_modeling_engine::{Mic, Values};
use processor::{Format, Rig};
use time::{Block, SampleRate};

const BLOCK: u32 = 512;
const LEN: usize = 48_000;

#[test]
#[ignore = "needs the private mic models (mic-models repository; FTS_MIC_MODELS or ~/.local/share/fts/mic-models; assets.txt): run with --ignored where they are"]
fn ld47k_renders_as_recorded_through_the_engine() {
    let folder = mic_modeling_engine::models_folder(std::env::var_os("FTS_MIC_MODELS"), None, std::env::var_os("HOME"));
    assert!(
        folder.join("48000/LD-47K.micm").is_file(),
        "this test needs the mic models: 48000/LD-47K.micm under {} (assets.txt)",
        folder.display()
    );
    // The reference's settings: pattern 2, 30° off axis, 25 % proximity.
    let mut values = Values::default();
    for (name, plain) in [(id::PATTERN_1, 2.0), (id::AXIS_1, 30.0), (id::PROXIMITY, 0.25)] {
        values.0[mic_modeling::position(name).unwrap()] = plain;
    }
    let rate = SampleRate::constant(48_000);
    let (_, mut mic) = Mic::with_values(values, rate, mic_modeling_engine::installed(folder)).expect("LD-47K");
    let format = Format {
        max_frames: BLOCK,
        channels: 2,
        events: 8,
    };
    let mut rig = Rig::new(&mic, &format);
    let (front, rear) = (signal::noise(LEN, 3), signal::noise(LEN, 4));
    let mut out = Vec::with_capacity(LEN);
    let mut block = Block::new(0, BLOCK, rate);
    let mut at = 0;
    while at < LEN {
        let frames = (BLOCK as usize).min(LEN - at) as u32;
        block = Block::new(block.start, frames, block.rate);
        rig.clear_inputs(frames);
        let sound = rig.input::<Audio>(0).unwrap();
        sound.channel_mut(0)[..frames as usize].copy_from_slice(&front[at..at + frames as usize]);
        sound.channel_mut(1)[..frames as usize].copy_from_slice(&rear[at..at + frames as usize]);
        rig.run(&mut mic, &block);
        out.extend(
            rig.output::<Audio>(0).unwrap().channel(0)[..frames as usize]
                .iter()
                .map(|s| f64::from(*s)),
        );
        at += frames as usize;
        block = Block::new(block.end(), BLOCK, block.rate);
    }
    let golden = Golden::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../mic-modeling-dsp"));
    if let Err(mismatch) = golden.check("mic/ld47k", &out) {
        panic!("mic/ld47k: {mismatch}");
    }
}
